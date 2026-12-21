use super::*;
use crate::play::world::Ignition;
use crate::random::RandomSource;

fn consumes_charge(mode: GameMode, ignition: Ignition) -> bool {
    mode != GameMode::Creative && matches!(ignition, Ignition::Lit { .. })
}

impl Player {
    pub(super) fn use_igniter(
        &mut self,
        session: &mut Session<'_>,
        against: [i32; 3],
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        if self.dead() || self.has_transient_items() {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let Some(stack) = self.inventory[index].as_mut() else {
            return Ok(false);
        };
        let registry = session.registry;
        let flint = stack.id == "minecraft:flint_and_steel";
        let (Some(expected), Ok(meta)) = (
            session.view.block(against),
            crate::menu::metadata(registry, stack),
        ) else {
            self.force_held_slot(session, index)?;
            return Ok(false);
        };
        if flint && meta.max_damage == 0 {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let original = stack.clone();
        let placement = BlockPlacement {
            door: None,
            against,
            hand,
            item: stack.clone(),
        };
        let tnt = *expected.name() == "minecraft:tnt" && !self.motion.shift;
        let ignited_tnt = tnt && session.level_time.rules().tnt_explodes;
        let result = if ignited_tnt {
            if !session
                .world
                .ignite_tnt(&session.view, against, session.slot)?
            {
                // A veto consumes the interaction, without wearing the tool.
                self.force_held_slot(session, index)?;
                self.swing_interaction(session, hand == 1, true)?;
                return Ok(true);
            }
            self.stats
                .increment(session, statistics::USED, &stack.id, 1);
            let pitch = if flint {
                1.
            } else {
                let pitch = (self.random.next_float() - self.random.next_float()) * 0.2 + 1.;
                if let Some(sound) =
                    registry.id("minecraft:sound_event", "minecraft:item.firecharge.use")
                {
                    session
                        .world
                        .effects
                        .block_sound(against, sound, 1., pitch, None);
                }
                pitch
            };
            Ignition::Lit {
                pos: against,
                pitch,
            }
        } else {
            if tnt {
                use crate::nbt::{Compound, Tag, write_network};
                let mut message = Compound::new();
                message.insert(
                    "translate",
                    Tag::String("block.minecraft.tnt.disabled".into()),
                );
                let mut payload =
                    write_network(&Tag::Compound(message)).map_err(io::Error::other)?;
                payload.push(1);
                session.conn.send(124, &payload)?;
            }
            session
                .world
                .ignite(&session.view, expected, session.slot, face, placement)?
        };
        let lit = match result {
            Ignition::Denied => {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            Ignition::Cancelled | Ignition::Reverted => false,
            Ignition::Lit { pos, pitch } => {
                // The owner played the sound before the placement callback.
                debug_assert!(pos == against || pos == redstone::offset(against, face));
                debug_assert!((0.8..=1.2).contains(&pitch));
                true
            }
        };

        // Both cancellations follow hurtAndBreak. Its draw and break animation
        // survive, but ItemStack.useOn restores the count and components.
        let survival = self.abilities.mode == GameMode::Survival;
        let changed = if survival && flint {
            let restore = (!lit).then(|| stack.clone());
            let wear = self.wear_and_break(session, index, 1, meta.max_damage);
            if let Some(previous) = restore {
                self.inventory[index] = Some(previous);
            }
            wear? && lit
        } else if !flint && consumes_charge(self.abilities.mode, result) {
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
            true
        } else {
            false
        };
        if matches!(result, Ignition::Reverted) {
            self.force_held_slot(session, index)?;
        } else if lit {
            if !ignited_tnt {
                self.complete_block_action(session, index, &original)?;
                if !flint && let Ignition::Lit { pos, .. } = result {
                    let event = if pos == against {
                        "minecraft:block_change"
                    } else {
                        "minecraft:block_place"
                    };
                    session.world.player_game_event(
                        session.slot.id,
                        pos.map(|coord| f64::from(coord) + 0.5),
                        event,
                    )?;
                }
            }
            session.flush()?;
            self.swing_interaction(session, hand == 1, true)?;
            if changed {
                self.send_slot(session.conn, registry, index)?;
            }
        }
        Ok(lit)
    }
}

#[test]
fn fire_charge_consumes_one_only_after_successful_ignition() {
    let lit = Ignition::Lit {
        pos: [3, 64, 5],
        pitch: 1.,
    };
    for mode in [GameMode::Survival, GameMode::Adventure, GameMode::Creative] {
        assert_eq!(consumes_charge(mode, lit), mode != GameMode::Creative);
        for veto in [Ignition::Denied, Ignition::Cancelled, Ignition::Reverted] {
            assert!(!consumes_charge(mode, veto));
        }
    }
}

#[test]
fn fire_charge_lights_blocks_and_air_on_the_owner_and_respects_ignite_veto() -> io::Result<()> {
    use crate::play::{FireAction, FireReply};
    use std::io::Cursor;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let denied = [43, 65, 42];
    let settings = PlaySettings {
        fire_events: Some(Arc::new(move |event| {
            if matches!(event.action, FireAction::Player { charge: true, .. })
                && event.pos == denied
            {
                FireReply::Cancel
            } else {
                FireReply::Allow
            }
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::open(root.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        id: [4; 16],
        name: "Builder".into(),
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        abilities: PlayerAbilities::new(GameMode::Survival),
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.pose.pos = [43.5, 65., 40.5];
    player.inventory[0] = Some(Item::new("minecraft:fire_charge", 7)?);
    slot.stage(
        player.pose,
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let clicked = [43, 65, 41];
    world.set_block(
        &session.view,
        [43, 64, 41],
        BlockState::new("minecraft:stone"),
    )?;
    for (block, count) in [
        ("minecraft:campfire", 6),
        ("minecraft:red_candle", 5),
        ("minecraft:candle_cake", 4),
    ] {
        world.set_block(
            &session.view,
            clicked,
            BlockState::new(block).with_property("lit", "false"),
        )?;
        assert!(player.use_igniter(&mut session, clicked, 0, 1)?, "{block}");
        let state = session.view.block(clicked).unwrap();
        assert_eq!(
            state
                .property("lit")
                .map(|lit| lit.to_string_lossy())
                .as_deref(),
            Some("true")
        );
        assert_eq!(player.inventory[0].as_ref().unwrap().count, count);
    }

    world.set_block(&session.view, denied, BlockState::new("minecraft:candle"))?;
    assert!(!player.use_igniter(&mut session, denied, 0, 1)?);
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 4);

    world.set_block(&session.view, clicked, BlockState::new("minecraft:stone"))?;
    assert!(player.use_igniter(&mut session, clicked, 0, 1)?);
    assert!(*session.view.block([43, 66, 41]).unwrap().name() == "minecraft:fire");
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 3);

    world.set_block(&session.view, clicked, BlockState::new("minecraft:tnt"))?;
    assert!(player.use_igniter(&mut session, clicked, 0, 1)?);
    assert!(*session.view.block(clicked).unwrap().name() == "minecraft:air");
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 2);

    for x in 42..=45 {
        for y in 64..=68 {
            if x == 42 || x == 45 || y == 64 || y == 68 {
                world.set_block(
                    &session.view,
                    [x, y, 45],
                    BlockState::new("minecraft:obsidian"),
                )?;
            }
        }
    }
    assert!(player.use_igniter(&mut session, [43, 64, 45], 0, 1)?);
    assert!(*session.view.block([43, 65, 45]).unwrap().name() == "minecraft:nether_portal");
    assert!(*session.view.block([44, 67, 45]).unwrap().name() == "minecraft:nether_portal");
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 1);
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
