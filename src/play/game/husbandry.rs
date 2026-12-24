//! ServerboundInteractPacket targets an entity rather than a block.
//! The owner validates the current mob before the connection spends an item.
use super::*;
use crate::mobs::Kind;
use world::AnimalAction as Action;

#[cfg(test)]
mod egg_tests;
mod inventory;

fn action(id: &str, secondary: bool) -> Option<Action> {
    if let Some(entity) = id.strip_suffix("_spawn_egg") {
        let kind = Kind::from_id(entity)?;
        return (kind.farm_animal() && kind != Kind::Frog).then_some(Action::SpawnEgg(kind));
    }
    match id {
        "minecraft:bowl" => Some(Action::Bowl),
        "minecraft:honeycomb" => Some(Action::Wax),
        _ if id.ends_with("_axe") => Some(Action::Scrape),
        "minecraft:bucket" => Some(Action::Milk),
        "minecraft:brush" => Some(Action::Brush),
        "minecraft:iron_ingot" => Some(Action::RepairGolem),
        "minecraft:gold_ingot" => Some(Action::Barter),
        "minecraft:flint_and_steel" => Some(Action::Ignite(false)),
        "minecraft:fire_charge" => Some(Action::Ignite(true)),
        "minecraft:saddle" => Some(Action::Saddle),
        "minecraft:pufferfish_bucket"
        | "minecraft:cod_bucket"
        | "minecraft:salmon_bucket"
        | "minecraft:tropical_fish_bucket" => Some(Action::Feed),
        "minecraft:shears" => Some(Action::Shear(secondary)),
        "minecraft:golden_dandelion" => Some(Action::ToggleAgeLock),
        _ if crate::entity_animals_variants::cow::flower_effect(id).is_some() => Some(Action::Feed),
        _ if [
            Kind::HappyGhast,
            Kind::Cow,
            Kind::Sheep,
            Kind::Pig,
            Kind::Chicken,
            Kind::Rabbit,
            Kind::Fox,
            Kind::Panda,
            Kind::Armadillo,
            Kind::Strider,
            Kind::Sniffer,
            Kind::Hoglin,
            Kind::Horse,
            Kind::ZombieHorse,
            Kind::TraderLlama,
            Kind::Nautilus,
            Kind::Camel,
            Kind::CamelHusk,
            Kind::Wolf,
            Kind::Cat,
            Kind::Bee,
            Kind::Axolotl,
            Kind::Frog,
            Kind::Tadpole,
            Kind::Dolphin,
            Kind::Turtle,
        ]
        .iter()
        .any(|kind| kind.is_food(id)) =>
        {
            Some(Action::Feed)
        }
        _ => {
            let color = id.strip_suffix("_dye")?;
            (0..16)
                .find(|&i| crate::mobs::wool_item(i).strip_suffix("_wool") == Some(color))
                .map(Action::Dye)
        }
    }
}

/// LpVec3 encodes a relative hit. ArmorStand.getClickedSlot uses its
/// vertical component when removing an item with an empty hand.
fn interaction(mut data: &[u8]) -> io::Result<(i32, bool, bool, [f64; 3])> {
    let entity = varint(&mut data, 5)? as i32;
    let offhand = match varint(&mut data, 5)? {
        0 => false,
        1 => true,
        _ => return Err(invalid("invalid interaction hand")),
    };
    let hit = crate::phys::Vec3::read_lp_stream(&mut data)?.to_array();
    let [shift] = read(&mut data)?;
    end(data)?;
    Ok((entity, offhand, shift != 0, hit))
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn decodes_all_hit_axes_and_both_hands() -> io::Result<()> {
        // Scale 8 uses a continuation byte. The packed axes are 0, 16383, 32766.
        let packed = (32766_u64 << 33) | (16383_u64 << 18) | 4;
        for offhand in [false, true] {
            let mut body = vec![42, offhand.into(), packed as u8, (packed >> 8) as u8];
            body.extend(((packed >> 16) as u32).to_be_bytes());
            body.extend([2, 1]);
            assert_eq!(interaction(&body)?, (42, offhand, true, [-8., 0., 8.]));
        }
        assert_eq!(interaction(&[42, 0, 0, 0])?, (42, false, false, [0.; 3]));
        Ok(())
    }

    fn with_animals(
        settings: PlaySettings,
        run: impl FnOnce(&mut Player, &mut Session<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let root = tempfile::tempdir()?;
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        let roster = Roster::default();
        world.registry = Some(registry.clone());
        let time = time::Time::start(root.path(), &registry, &world, None)?;
        world.time = Some(time.clone());
        world.install_mobs(
            root.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    name: "Alex".into(),
                    id: [3; 16],
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let (view, _) = world.watch(CENTER)?;
        let clock = world.live.control(CENTER).unwrap();
        clock.post(crate::tick::Action::Pause).unwrap();
        slot.on_owner(&world.live, || ())?;
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        player.abilities.change_mode(GameMode::Survival, true);
        player.pose.pos = [40.5, 64., 40.5];
        session.refresh(&player)?;

        let result = run(&mut player, &mut session);
        executor.shutdown().unwrap();
        result
    }

    #[test]
    fn golden_dandelion_age_lock_veto_preserves_mob_and_offhand() -> io::Result<()> {
        use crate::commands::{Command, CommandSet};

        let (send, events) = std::sync::mpsc::channel();
        let first = AtomicBool::new(true);
        let settings = PlaySettings {
            paper_events: crate::play::PaperEvents {
                age_lock: Some(Arc::new(move |event| {
                    send.send((
                        event.player,
                        event.entity,
                        event.mob.kind,
                        event.age,
                        event.proposed,
                        event.offhand,
                        event.item.clone(),
                    ))
                    .unwrap();
                    !first.swap(false, Ordering::Relaxed)
                })),
                ..Default::default()
            },
            ..Default::default()
        };
        with_animals(settings, |player, session| {
            let pos = [40.5, 64., 42.5];
            let Command::Summon { entity, .. } = CommandSet::all()
                .parse("summon cow ~ ~ ~ {Age:-100}", pos, session.registry)
                .unwrap()
            else {
                panic!("expected summon");
            };
            let id = session.world.summon_command(&session.view, &entity, pos)?;
            let stack = Item::new("golden_dandelion", 2)?;
            player.inventory[40] = Some(stack.clone());
            let mut packet = Vec::new();
            put_varint(&mut packet, id as usize);
            packet.extend([1, 0, 0]);
            let world = session.world;
            let snapshot = || {
                world
                    .mob_snapshot(CENTER)
                    .into_iter()
                    .find_map(|group| group.iter().find(|mob| mob.id == id).cloned())
                    .expect("summoned calf")
            };
            let before = snapshot();
            assert_eq!(before.age, -100);
            assert!(!before.age_locked);

            player.interact_animal(session, &packet)?;
            assert_eq!(
                events.try_recv().unwrap(),
                (
                    session.slot.id,
                    id,
                    "minecraft:cow",
                    -100,
                    true,
                    true,
                    stack.clone()
                )
            );
            let denied = snapshot();
            assert_eq!(denied.age, before.age);
            assert_eq!(denied.age_locked, before.age_locked);
            assert_eq!(denied.brain.age_lock_timer, before.brain.age_lock_timer);
            assert_eq!(player.inventory[40], Some(stack.clone()));

            player.interact_animal(session, &packet)?;
            assert_eq!(
                events.try_recv().unwrap(),
                (
                    session.slot.id,
                    id,
                    "minecraft:cow",
                    -100,
                    true,
                    true,
                    stack
                )
            );
            assert!(snapshot().age_locked);
            assert_eq!(player.inventory[40].as_ref().unwrap().count, 1);
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn precise_offhand_veto_prevents_dyeing() -> io::Result<()> {
        let (send, events) = std::sync::mpsc::channel();
        let first = AtomicBool::new(true);
        let settings = PlaySettings {
            player_action_events: Some(Arc::new(move |_, event| {
                send.send(event).unwrap();
                !matches!(event, PlayerAction::InteractAtEntity { .. })
                    || !first.swap(false, Ordering::Relaxed)
            })),
            ..Default::default()
        };
        with_animals(settings, |player, session| {
            let target =
                session
                    .world
                    .summon(&session.view, "minecraft:sheep", [40.5, 64., 42.5])?;
            let mut body = Vec::new();
            put_varint(&mut body, target as usize);
            body.push(1);
            crate::phys::Vec3::new(-1., 0., 1.).write_lp_stream(&mut body);
            body.push(0);
            let precise = PlayerAction::InteractAtEntity {
                target,
                offhand: true,
                hit: [-1., 0., 1.],
            };
            player.inventory[40] = Some(Item::new("blue_dye", 1)?);
            player.interact_animal(session, &body)?;
            assert_eq!(events.try_iter().collect::<Vec<_>>(), [precise]);
            assert_eq!(player.inventory[40].as_ref().unwrap().count, 1);
            player.interact_animal(session, &body)?;
            assert_eq!(
                events.try_iter().collect::<Vec<_>>(),
                [precise, PlayerAction::ArmSwing { offhand: true }]
            );
            assert!(player.inventory[40].is_none());
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn live_entity_reach_gates_callbacks_dye_and_mount_menus() -> io::Result<()> {
        use crate::attributes::Key;
        use crate::commands::{Command, CommandSet};
        let (send, events) = std::sync::mpsc::channel();
        let settings = PlaySettings {
            paper: Some(Arc::new(crate::config::PaperConfig::from_yaml(
                "misc:\n  client-interaction-leniency-distance: 1.5\n",
                "",
                Default::default(),
                &mut Default::default(),
                None,
            )?)),
            player_action_events: Some(Arc::new(move |_, event| {
                send.send(event).unwrap();
                true
            })),
            ..Default::default()
        };
        with_animals(settings, |player, session| {
            assert_eq!(session.interaction_buffer, 1.5);
            let pos = [40.5, 64., 32.5];
            let sheep = session
                .world
                .summon(&session.view, "minecraft:sheep", pos)?;
            let mut body = Vec::new();
            put_varint(&mut body, sheep as usize);
            body.extend([0, 0, 0]);
            player.inventory[0] = Some(Item::new("blue_dye", 1)?);
            player.attributes.set(Key::EntityRange, 5.);
            player.interact_animal(session, &body)?;
            assert!(events.try_recv().is_err());
            assert!(player.inventory[0].is_some());
            player.attributes.set(Key::EntityRange, 7.);
            player.interact_animal(session, &body)?;
            assert!(
                matches!(events.try_recv(), Ok(PlayerAction::InteractAtEntity { target, .. }) if target == sheep)
            );
            assert!(player.inventory[0].is_none());

            let camel = session
                .world
                .summon(&session.view, "minecraft:camel", pos)?;
            let Command::Summon { entity, .. } = CommandSet::all()
                .parse("summon oak_chest_boat", pos, session.registry)
                .unwrap()
            else {
                panic!("expected summon")
            };
            let boat = session.world.summon_command(&session.view, &entity, pos)?;
            for id in [camel, boat] {
                let mut click = Vec::new();
                put_varint(&mut click, id as usize);
                click.extend([0, 0, 1]);
                player.attributes.set(Key::EntityRange, 4.);
                player.interact_animal(session, &click)?;
                assert_eq!(player.menus.active.id(), 0);
                player.attributes.set(Key::EntityRange, 7.);
                player.interact_animal(session, &click)?;
                assert_ne!(player.menus.active.id(), 0);
                player.attributes.set(Key::EntityRange, 4.);
                player.poll_menu(session)?;
                assert_ne!(player.menus.active.id(), 0);
                player.attributes.set(Key::EntityRange, 1.);
                player.poll_menu(session)?;
                assert_eq!(player.menus.active.id(), 0);
            }
            Ok(())
        })
    }
}

impl Player {
    fn finish_lead(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
        index: usize,
        offhand: bool,
        shift: bool,
        reply: world::LeadUse,
    ) -> io::Result<()> {
        use world::LeadUse;
        match reply {
            LeadUse::Denied(attach) => {
                if attach {
                    mobs::send_link(session.conn, entity, None)?;
                }
                return self.force_held_slot(session, index);
            }
            LeadUse::Cut => {
                return self.finish_husbandry(session, offhand, Action::Shear(shift), None, true);
            }
            LeadUse::Attach if self.vulnerable() => {
                let hand = self.inventory[index]
                    .as_mut()
                    .expect("attached from held lead");
                hand.count -= 1;
                if hand.count == 0 {
                    self.inventory[index] = None;
                }
                self.sync_inventory_hand(session, index, false)?;
            }
            _ => {}
        }
        session.flush_effects(false)?;
        self.swing_interaction(
            session,
            offhand,
            !matches!(reply, LeadUse::Attach | LeadUse::Transfer),
        )
    }

    pub(super) fn interact_animal(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        let (entity, offhand, shift, hit) = interaction(data)?;
        if entity == session.slot.id && self.abilities.mode != GameMode::Spectator {
            return Err(invalid("cannot interact with self"));
        }
        self.motion.shift = shift;
        let index = if offhand { 40 } else { self.selected };
        let eye = self.entity_eye();
        let reach = self.entity_reach(session.interaction_buffer);
        let vehicle = session.world.find_boat(session.view.center, entity);
        if (session.controls.is_some() || session.world.player_action_events.is_some())
            && !self.dead()
        {
            let in_reach = |bounds| entity_in_reach(eye, bounds, reach);
            let target = session
                .world
                .access()
                .plugin_entities(entity)
                .into_iter()
                .find(|target| {
                    in_reach(target.bounds)
                        && !session.slot.visibility.hidden_mobs().contains(&target.uuid)
                })
                .map(|target| (target.uuid, target.kind))
                .or_else(|| {
                    let players = session.slot.roster.entities();
                    let target = players.state(entity)?;
                    if target.dimension != session.world.dimension()
                        || !players.can_see(session.slot.id, entity)
                    {
                        return None;
                    }
                    let [width, height] = players.dimensions(entity)?;
                    let [x, y, z] = target.location.pos;
                    let radius = width * 0.5;
                    if !in_reach(crate::registry::CollisionBox {
                        min: [x - radius, y, z - radius],
                        max: [x + radius, y + height, z + radius],
                    }) {
                        return None;
                    }
                    Some((players.plugin_player_uuid(entity)?, "minecraft:player"))
                });
            if let Some(target) = target
                && !session.allow_entity_interaction(entity, target, offhand, shift, hit)?
            {
                return self.force_held_slot(session, index);
            }
        }
        // AbstractBoat delegates to Entity.interact before boarding or
        // opening the chest. A spectator can still inspect the inventory.
        if let Some(boat) = vehicle.as_ref().filter(|b| !b.is_cart())
            && self.abilities.mode != GameMode::Spectator
            && !self.dead()
            && self.sleeping_pos().is_none()
            && self.life.active.is_none()
            && self.menus.active.id() == 0
            && !self.has_transient_items()
        {
            let held = self.inventory[index].as_ref().map(|s| s.id.as_str());
            if (shift
                || matches!(held, Some("minecraft:lead" | "minecraft:shears"))
                || boat.leash.and_then(|link| link.holder) == Some(session.slot.id))
                && let Some(reply) = session.world.interact_leash(
                    &session.view,
                    session.slot,
                    entity,
                    reach,
                    offhand,
                    shift,
                    held,
                )?
            {
                return self.finish_lead(session, entity, index, offhand, shift, reply);
            }
        }
        if self.interact_boat_chest(session, entity, shift, offhand)? {
            return Ok(());
        }
        if self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        if self.dead()
            || self.sleeping_pos().is_some()
            || self.life.active.is_some()
            || self.menus.active.id() != 0
            || self.has_transient_items()
        {
            return self.force_held_slot(session, index);
        }
        // Interaction.interact records the clicking player and game time,
        // then the `response` flag decides whether the hand swings.
        if let Some(response) = session.world.click_interaction(
            entity,
            session.slot.profile_id,
            false,
            session.level_time.game_time(),
        ) {
            if response {
                self.swing_interaction(session, offhand, false)?;
            }
            return Ok(());
        }
        if session.world.cushion(session.view.center, entity).is_some() {
            if !shift && self.ride.is_none() && self.sit_cushion(session, entity, eye, reach)? {
                self.swing_interaction(session, offhand, false)?;
            }
            return Ok(());
        }
        if vehicle.is_some_and(|cart| cart.kind == world::Boat::FURNACE_CART) {
            let fuel = self.inventory[index].as_ref().is_some_and(|item| {
                item.count > 0
                    && matches!(item.id.as_str(), "minecraft:coal" | "minecraft:charcoal")
            });
            let Some(spent) =
                session
                    .world
                    .fuel_cart(&session.view, session.slot, entity, reach, fuel)?
            else {
                return self.force_held_slot(session, index);
            };
            if spent && self.abilities.mode != GameMode::Creative {
                let item = self.inventory[index].as_mut().unwrap();
                item.count -= 1;
                if item.count == 0 {
                    self.inventory[index] = None;
                }
                self.sync_inventory_hand(session, index, false)?;
            }
            // MinecartFurnace consumes the interaction even for an empty
            // hand, an unrelated item or a completely full furnace.
            return self.swing_interaction(session, offhand, false);
        }
        {
            let creative = self.abilities.mode == GameMode::Creative;
            let action = world::FrameAction::Use(self.inventory[index].clone(), u32::from(offhand));
            if let Some(outcome) = session.world.use_frame(
                &session.view,
                session.slot,
                entity,
                eye,
                reach,
                creative,
                action,
            )? {
                match outcome {
                    world::FrameResult::Denied => return self.force_held_slot(session, index),
                    world::FrameResult::Cancelled => return self.sync_contents(session),
                    world::FrameResult::Placed if !creative => {
                        if let Some(item) = self.inventory[index].as_mut() {
                            item.count -= 1;
                            if item.count == 0 {
                                self.inventory[index] = None;
                            }
                        }
                        self.sync_inventory_hand(session, index, false)?;
                    }
                    _ => {}
                }
                return self.swing_interaction(session, offhand, true);
            }
        }
        // Mob.checkAndHandleImportantInteractions runs before lead and
        // mob-specific uses. ArmorStand passes a name tag through to
        // Player.interactOn, which invokes the same item handler.
        if let Some(name) = self.inventory[index]
            .as_ref()
            .filter(|item| item.id == "minecraft:name_tag" && item.count > 0)
            .and_then(Item::custom_name)
            && let Some(applied) =
                session
                    .world
                    .name_entity(&session.view, session.slot, entity, eye, reach, name)?
        {
            if !applied {
                return self.force_held_slot(session, index);
            }
            if self.abilities.mode != GameMode::Creative {
                let item = self.inventory[index].as_mut().unwrap();
                item.count -= 1;
                if item.count == 0 {
                    self.inventory[index] = None;
                }
                self.sync_inventory_hand(session, index, false)?;
            }
            return self.swing_interaction(session, offhand, true);
        }
        match session.world.use_stand(
            &session.view,
            session.slot,
            offhand as u8,
            self.inventory[index].as_ref(),
            world::StandAction::Use {
                i: entity,
                y: hit[1],
            },
        )? {
            world::StandReply::Swap(stack) => {
                self.inventory[index] = stack;
                self.sync_inventory_hand(session, index, false)?;
                return self.swing_interaction(session, offhand, false);
            }
            world::StandReply::Handled => return self.swing_interaction(session, offhand, false),
            world::StandReply::Cancelled | world::StandReply::Denied => {
                return self.force_held_slot(session, index);
            }
            world::StandReply::Pass => {}
        }
        // Use this snapshot for routing only. All mutations recheck reach
        // and current entity state on the owning region.
        let (target, holder, villager) = session
            .world
            .mob_snapshot(session.view.center)
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == entity)
            .map(|mob| {
                (
                    Some((mob.kind, mob.can_toggle_age_lock())),
                    mob.leash_holder(),
                    matches!(mob.kind, Kind::Villager | Kind::WanderingTrader)
                        .then_some((mob.villager.level, mob.baby())),
                )
            })
            .unwrap_or_default();
        let action = self.inventory[index]
            .as_ref()
            .and_then(|stack| action(&stack.id, shift));
        if matches!(target, Some((Kind::ZombieHorse | Kind::CamelHusk, _))) {
            session
                .world
                .persist_zombie_horse(&session.view, entity, eye, reach)?;
        }
        // Mob.checkAndHandleImportantInteractions precedes Entity.interact.
        let matching_egg = matches!(
            (target, action),
            (Some((kind, _)), Some(Action::SpawnEgg(egg))) if kind == egg
        );
        // Entity.interact checks leash connections before equipment, milk
        // and mob-specific uses. A lead in either hand may attach a new one.
        let held = self.inventory[index]
            .as_ref()
            .map(|stack| stack.id.as_str());
        if target.is_none()
            && let Some(reply) = session.world.use_knot(
                &session.view,
                session.slot,
                offhand,
                world::KnotAction::Use {
                    entity,
                    reach,
                    shift,
                    cut: held == Some("minecraft:shears"),
                },
            )?
        {
            if matches!(reply, world::LeadUse::Cut) {
                return self.finish_husbandry(session, offhand, Action::Shear(shift), None, true);
            }
            if matches!(reply, world::LeadUse::Denied(_)) {
                return self.force_held_slot(session, index);
            }
            session.flush_effects(false)?;
            return self.swing_interaction(session, offhand, true);
        }
        if !matching_egg
            && target.is_some_and(|(kind, _)| kind.supports_lead())
            && (shift
                || matches!(held, Some("minecraft:lead" | "minecraft:shears"))
                || holder == Some(session.slot.id))
            && let Some(reply) = session.world.interact_leash(
                &session.view,
                session.slot,
                entity,
                reach,
                offhand,
                shift,
                held,
            )?
        {
            return self.finish_lead(session, entity, index, offhand, shift, reply);
        }
        if held.is_none()
            && matches!(target, Some((Kind::CopperGolem, _)))
            && session.world.reclaim_copper_stack(
                &session.view,
                entity,
                eye,
                reach,
                self.pose.pos,
            )?
        {
            session.flush_effects(false)?;
            return self.swing_interaction(session, offhand, true);
        }
        if matches!(target, Some((Kind::SulfurCube, _)))
            && let Some(held) = self.inventory[index].clone()
            && let Some(action) = session.world.use_sulfur_cube(
                &session.view,
                session.slot,
                entity,
                eye,
                reach,
                offhand,
                held,
            )?
        {
            return self.finish_husbandry(session, offhand, action, None, true);
        }
        if matches!(target, Some((Kind::Allay, _))) {
            let Some(sample) = session.world.interact_allay(
                &session.view,
                session.slot,
                entity,
                reach,
                offhand,
                self.inventory[index].as_ref(),
            )?
            else {
                return self.force_held_slot(session, index);
            };
            if let Some(sample) = sample {
                // Taking the sample requires an empty main hand, but add()
                // first prefers an existing compatible stack, even offhand.
                let counts = self
                    .inventory
                    .each_ref()
                    .map(|s| s.as_ref().map(|i| i.count));
                crate::drops::give(
                    &sample,
                    &mut self.inventory,
                    self.selected,
                    session.registry,
                )?;
                for (slot, before) in counts.into_iter().enumerate() {
                    if self.inventory[slot].as_ref().map(|i| i.count) != before {
                        let raw = match slot {
                            0..=8 => slot + 36,
                            40 => 45,
                            _ => slot,
                        };
                        self.sync_inventory_slot(session, raw, None)?;
                    }
                }
            } else if self.vulnerable() {
                let hand = self.inventory[index]
                    .as_mut()
                    .expect("allay accepted sample");
                hand.count -= 1;
                if hand.count == 0 {
                    self.inventory[index] = None;
                }
                self.sync_inventory_hand(session, index, false)?;
            }
            return self.swing_interaction(session, offhand, true);
        }
        if held == Some("minecraft:water_bucket")
            && target.is_some_and(|(kind, _)| kind.fish() || kind == Kind::Axolotl)
        {
            let item = self.inventory[index].as_ref().unwrap().clone();
            let reply = session.world.catch_fish(
                &session.view,
                session.slot,
                entity,
                eye,
                reach,
                offhand,
                item,
            )?;
            let BucketReply::Replace(result) = reply else {
                self.sync_contents(session)?;
                return mobs::resend_mob(session, entity);
            };
            let criterion = result.clone();
            self.fill_unlimited(session, index, result)?;
            if let Some(bucket) = criterion {
                self.advance_item_event(
                    session,
                    crate::advancements::Event::FilledBucket,
                    &bucket,
                )?;
            }
            return self.swing_interaction(session, offhand, true);
        }
        if matches!(target, Some((Kind::ZombieVillager, _)))
            && let Some(apple) = self.inventory[index].as_ref()
            && apple.id == "minecraft:golden_apple"
            && apple.count > 0
        {
            crate::menu::metadata(session.registry, apple)?;
            return match session
                .world
                .cure_zombie(&session.view, session.slot, entity, reach)?
            {
                // SUCCESS_SERVER spends one apple before the server swing.
                Some(true) => self.finish_husbandry(session, offhand, Action::Feed, None, false),
                // Without weakness CONSUME handles the click but does not
                // eat the apple, swing, or fall through to the other hand.
                Some(false) => Ok(()),
                None => self.force_held_slot(session, index),
            };
        }
        if let Some((level, baby)) = villager
            && held != Some("minecraft:villager_spawn_egg")
            && !matching_egg
            && !(target.is_some_and(|(_, lock)| lock)
                && matches!(action, Some(Action::ToggleAgeLock)))
        {
            return self.open_merchant(session, entity, level, baby, offhand);
        }
        // AbstractHorse gives secondary use priority over food and equipment.
        if shift && !matching_egg && self.open_horse(session, entity, false)? {
            return self.swing_interaction(session, offhand, true);
        }
        if let Some(stack) = &self.inventory[index]
            && (matches!(stack.id.as_str(), "minecraft:saddle" | "minecraft:chest")
                || crate::mobs::Horse::harness(stack)
                || crate::mobs::Horse::accepts_armor(stack)
                || crate::mobs::Horse::accepts_carpet(stack)
                || crate::mobs::Horse::accepts_nautilus_armor(stack))
            && session
                .world
                .equip_horse(&session.view, session.slot, entity, reach, stack)?
        {
            if self.abilities.mode != GameMode::Creative {
                let stack = self.inventory[index].as_mut().expect("equipped from hand");
                stack.count -= 1;
                if stack.count == 0 {
                    self.inventory[index] = None;
                }
                self.sync_inventory_hand(session, index, false)?;
            }
            return self.swing_interaction(session, offhand, true);
        }
        if let Some((
            kind @ (Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot | Kind::Panda),
            can_lock,
        )) = target
            && !matches!(action, Some(Action::SpawnEgg(egg)) if egg == kind)
            && !(can_lock && matches!(action, Some(Action::ToggleAgeLock)))
        {
            let stack = self.inventory[index].as_ref();
            if let Some(item) = stack {
                crate::menu::metadata(session.registry, item)?;
            }
            return match session.world.use_pet(
                &session.view,
                session.slot,
                entity,
                reach,
                stack,
                action,
                offhand,
            )? {
                Some(world::PetReply::CorrectCollar { color, spent }) => {
                    // Paper resynchronizes the player's predicted dye even
                    // when the final color equals the previous tracker value.
                    let mut delta = crate::drops::wire::header(entity);
                    let collar = if kind == Kind::Cat { 23 } else { 21 };
                    delta.extend([collar, 1, color, 0xff]);
                    session
                        .conn
                        .send(crate::drops::wire::SET_ENTITY_DATA, &delta)?;
                    if spent {
                        self.finish_husbandry(session, offhand, Action::Dye(color), None, true)
                    } else if self.vulnerable() {
                        self.force_held_slot(session, index)
                    } else {
                        Ok(())
                    }
                }
                Some(world::PetReply::Order) => self.swing_interaction(session, offhand, true),
                Some(world::PetReply::Shear) => {
                    self.finish_husbandry(session, offhand, Action::Shear(false), None, true)
                }
                Some(world::PetReply::Spend { predicted }) => {
                    self.finish_husbandry(session, offhand, Action::Feed, None, predicted)
                }
                None if stack.is_some() => self.force_held_slot(session, index),
                None => Ok(()),
            };
        }
        let horse_shears = matches!(action, Some(Action::Shear(false)))
            && target.is_some_and(|(kind, _)| {
                kind.horse_family() || kind.nautilus() || kind == Kind::HappyGhast
            });
        if horse_shears {
            crate::menu::metadata(session.registry, self.inventory[index].as_ref().unwrap())?;
            if session
                .world
                .shear_horse(&session.view, session.slot, entity, reach)?
            {
                return self.finish_husbandry(session, offhand, Action::Shear(false), None, true);
            }
        }
        // Empty hands and non-food uses reach Pig/Strider.mobInteract.
        // Entity shearing and Mob's spawn egg handling have priority.
        if !shift
            && self.ride.is_none()
            && self.mount(
                session,
                entity,
                index,
                eye,
                reach,
                horse_shears || !matches!(action, Some(Action::Shear(_) | Action::SpawnEgg(_))),
            )?
        {
            if matches!(target, Some((Kind::Camel | Kind::CamelHusk, _))) {
                // Camel.mobInteract returns CONSUME when starting a ride.
                return Ok(());
            }
            return self.swing_interaction(session, offhand, true);
        }
        let (Some(stack), Some(action)) = (self.inventory[index].as_ref(), action) else {
            return Ok(());
        };
        crate::menu::metadata(session.registry, stack)?;
        let request = world::AnimalUse {
            entity,
            eye,
            reach,
            action,
            actor: session.slot,
            origin: self.pose.pos,
            offhand,
            stack,
        };
        let Some((reply, predicted)) = session.world.use_animal(&session.view, request)? else {
            // SpawnEggItem returns PASS on a mismatch. The client has
            // predicted neither a swing nor an inventory change.
            if matches!(action, Action::SpawnEgg(_)) {
                return Ok(());
            }
            return self.force_held_slot(session, index);
        };
        let result = match reply {
            BucketReply::Cancel if matches!(action, Action::ToggleAgeLock) => {
                if let Some(age_locked) = session
                    .world
                    .mob_snapshot(session.view.center)
                    .iter()
                    .find_map(|group| {
                        group
                            .iter()
                            .find(|mob| mob.id == entity)
                            .map(|mob| mob.age_locked)
                    })
                {
                    let mut metadata = crate::drops::wire::header(entity);
                    metadata.extend([17, 8, u8::from(age_locked), 0xff]);
                    session
                        .conn
                        .send(crate::drops::wire::SET_ENTITY_DATA, &metadata)?;
                }
                return if self.abilities.mode == GameMode::Creative {
                    Ok(())
                } else {
                    self.force_held_slot(session, index)
                };
            }
            BucketReply::Cancel => return self.sync_contents(session),
            BucketReply::Replace(stack) => stack,
            BucketReply::Allow
                if matches!(action, Action::Feed)
                    && (stack.id == "minecraft:tropical_fish_bucket"
                        && matches!(target, Some((Kind::Axolotl, _)))
                        || target.is_some_and(|(kind, _)| kind.nautilus())
                            && matches!(
                                stack.id.as_str(),
                                "minecraft:cod_bucket"
                                    | "minecraft:salmon_bucket"
                                    | "minecraft:pufferfish_bucket"
                                    | "minecraft:tropical_fish_bucket"
                            )) =>
            {
                Some(Item::new("minecraft:water_bucket", 1)?)
            }
            BucketReply::Allow if matches!(action, Action::Milk) => {
                Some(Item::new("minecraft:milk_bucket", 1)?)
            }
            BucketReply::Allow => None,
        };
        self.finish_husbandry(session, offhand, action, result, predicted)
    }
}

#[test]
fn mooshroom_and_copper_golem_packets_exchange_and_wear_only_on_success() -> io::Result<()> {
    use std::io::Cursor;
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [3; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    slot.on_owner(&world.live, || ())?;
    let cow = world.summon(&view, "minecraft:mooshroom", [40.5, 64., 42.5])?;
    let golem = world.summon(&view, "minecraft:copper_golem", [42.5, 64., 40.5])?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.abilities.change_mode(GameMode::Survival, true);
    player.pose.pos = [40.5, 64., 40.5];
    session.refresh(&player)?;
    let packet = |id| {
        let mut payload = Vec::new();
        put_varint(&mut payload, id as usize);
        payload.extend([0, 0, 0]);
        Packet { id: 26, payload }
    };
    for (source, filled) in [("bowl", "mushroom_stew"), ("bucket", "milk_bucket")] {
        player.inventory[0] = Some(Item::new(source, 1)?);
        player.handle(packet(cow), &mut session)?;
        assert_eq!(player.inventory[0], Some(Item::new(filled, 1)?));
    }
    player.inventory[0] = Some(Item::new("honeycomb", 2)?);
    for _ in 0..2 {
        player.handle(packet(golem), &mut session)?;
    }
    assert_eq!(player.inventory[0], Some(Item::new("honeycomb", 1)?));
    player.inventory[0] = Some(Item::new("iron_axe", 1)?);
    for _ in 0..2 {
        player.handle(packet(golem), &mut session)?;
    }
    assert_eq!(player.inventory[0].as_ref().unwrap().damage(), 1);
    player.abilities.change_mode(GameMode::Creative, true);
    for name in ["honeycomb", "iron_axe"] {
        player.inventory[0] = Some(Item::new(name, 1)?);
        player.handle(packet(golem), &mut session)?;
        assert_eq!(player.inventory[0], Some(Item::new(name, 1)?));
    }
    executor.shutdown().unwrap();
    Ok(())
}
