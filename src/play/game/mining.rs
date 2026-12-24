//! ServerPlayerGameMode's start, stop and delayed completion. Timing follows
//! the player's entity scheduler across region ownership changes.
use super::{interaction::BlockInteraction, *};
use crate::registry::MiningResult;

pub(super) struct Dig {
    pos: [i32; 3],
    state: BlockState,
    started: i64,
    delayed: bool,
}

fn ice_melts(
    registry: &RegistrySnapshot,
    below: Option<&BlockState>,
    mode: GameMode,
    silk: bool,
    evaporates: bool,
) -> bool {
    mode == GameMode::Survival
        && !silk
        && !evaporates
        && below.is_some_and(|state| {
            *state.name() == "minecraft:water"
                || *state.name() == "minecraft:lava"
                || registry
                    .chunk_metadata(state)
                    .is_some_and(|meta| meta.blocks_motion)
        })
}

fn progress(speed: f32, hardness: f32, correct: bool, grounded: bool) -> f32 {
    if hardness == -1.0 {
        return 0.0;
    }
    let mut speed = speed;
    if !grounded {
        speed /= 5.0;
    }
    speed / hardness / if correct { 30.0 } else { 100.0 }
}

impl Player {
    fn mining_tool(
        &self,
        registry: &RegistrySnapshot,
        target: &BlockState,
    ) -> io::Result<(MiningResult, u32, bool)> {
        let block = registry
            .id("minecraft:block", &target.name().to_string_lossy())
            .ok_or_else(|| invalid("unknown mining target"))?;
        Ok(crate::loot::stack_tool(
            registry,
            self.inventory[self.selected].as_ref(),
            block,
        ))
    }

    fn progress(&self, session: &Session<'_>, dig: &Dig) -> io::Result<f32> {
        let registry = session.registry;
        let state = registry
            .chunk_metadata(&dig.state)
            .ok_or_else(|| invalid("unknown mining target"))?;
        let (tool, _, _) = self.mining_tool(registry, &dig.state)?;
        let water = hazards::Contact::at(session, self, false)?.underwater;
        let passives = self.passives();
        use crate::attributes::Key;
        let base = if tool.speed > 1. && self.attributes.has(Key::Efficiency) {
            tool.speed + self.command_value(Key::Efficiency, 0.) as f32
        } else {
            passives.mining_speed(tool.speed, false)
        };
        let mut speed =
            self.life.effects.dig_speed(base) * self.command_value(Key::BreakSpeed, 1.) as f32;
        if water {
            speed *= self.command_value(Key::Submerged, passives.submerged_mining_speed()) as f32;
        }
        let per_tick = progress(
            speed,
            state.destroy_speed,
            !state.requires_correct_tool || tool.correct_for_drops,
            self.pose.grounded,
        );
        let elapsed = session.slot.tick().wrapping_sub(dig.started) as i32;
        Ok(per_tick * elapsed.wrapping_add(1) as f32)
    }

    pub(super) fn left_click_block_target(
        &self,
        session: &Session<'_>,
    ) -> Option<crate::targeting::Hit> {
        let [x, y, z] = self.pose.pos;
        session.targeting?.cast(
            [x, y + self.geometry().eye(), z],
            self.pose.rotation,
            self.block_range(),
            false,
            |pos| session.registry.block_id(&session.view.block(pos)?),
        )
    }

    fn left_click_face(&self, session: &Session<'_>, pos: [i32; 3]) -> usize {
        if let Some(hit) = self
            .left_click_block_target(session)
            .filter(|hit| hit.pos == pos)
        {
            return hit.face as usize;
        }
        let [x, y, z] = crate::targeting::view_vector(self.pose.rotation);
        [-y, y, -z, z, -x, x]
            .into_iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(1, |(face, _)| face)
    }

    fn left_click_block(&self, session: &mut Session<'_>, pos: [i32; 3]) -> io::Result<bool> {
        Ok(session.controls.is_some()
            && session
                .control(PlayerControl::LeftClickBlock {
                    pos,
                    face: self.left_click_face(session, pos),
                    sneaking: self.motion.shift,
                    item: self.inventory[self.selected].clone(),
                })?
                .cancelled)
    }

    fn block_damage(
        &self,
        session: &Session<'_>,
        pos: [i32; 3],
        instant: bool,
    ) -> io::Result<Option<bool>> {
        let Some(handler) = session.world.block_damage_events.clone() else {
            return Ok(Some(instant));
        };
        let event = BlockDamageEvent {
            player: session.slot.actor(),
            pos,
            face: self.left_click_face(session, pos) as u8,
            instant,
        };
        session
            .slot
            .on_owner(&session.world.live, move || handler(event))
    }

    pub(super) fn start_mining(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        match session.block_interaction(pos) {
            BlockInteraction::SpawnProtected => {
                session.send_spawn_protection(pos)?;
                // Canvas keeps the previous dig and acknowledges the prediction.
                return Ok(true);
            }
            BlockInteraction::OutsideBorder => {
                // CraftBukkit still reports the click before correcting the block.
                self.left_click_block(session, pos)?;
                session.correct(pos)?;
                if let Some(chunk) = session.view.chunk(ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
                    && let Some(packet) =
                        crate::chunk_wire::block_entity_update(&chunk, session.registry, pos)
                            .map_err(io::Error::other)?
                {
                    session
                        .conn
                        .send(crate::protocol::sign::BLOCK_ENTITY_DATA, &packet)?;
                }
                return Ok(true);
            }
            BlockInteraction::Allowed => {}
        }
        self.mining = None;
        let Some(state) = session.view.block(pos) else {
            return Ok(false);
        };
        if session.registry.is_air(&state)
            || matches!(
                state.name().to_string_lossy().as_str(),
                "minecraft:water" | "minecraft:lava"
            )
        {
            return Ok(false);
        }
        if self.left_click_block(session, pos)? {
            // The action handler corrects the block and acknowledges the sequence.
            return Ok(false);
        }
        let mut dig = Dig {
            pos,
            state,
            started: session.slot.tick(),
            delayed: false,
        };
        if self.abilities.mode == GameMode::Creative {
            if self.inventory[self.selected]
                .as_ref()
                .is_some_and(|item| item.id == super::interaction::debug_stick::ID)
            {
                self.use_debug_stick(session, pos, dig.state, self.selected, false)?;
                return Ok(false);
            }
            if !self.mining_tool(session.registry, &dig.state)?.2 {
                return Ok(false);
            }
            return match self.block_damage(session, pos, true)? {
                None => Ok(false),
                Some(true) => self.harvest(session, dig),
                Some(false) => {
                    self.mining = Some(dig);
                    Ok(true)
                }
            };
        }
        if *dig.state.name() == crate::redstone::music::NOTE
            && session
                .world
                .strike_note(&session.view, pos, &dig.state, session.slot.id)?
        {
            self.stats.custom(session, "minecraft:play_noteblock", 1);
        }
        if self.attack_block(session, pos, &mut dig.state)? {
            return Ok(true);
        }
        let progress = self.progress(session, &dig)?;
        match self.block_damage(session, pos, progress >= 1.0)? {
            None => return Ok(false),
            Some(true) => return self.harvest(session, dig),
            Some(false) => {}
        }
        if progress == 0.0 {
            return Ok(false);
        }
        self.mining = Some(dig);
        Ok(true)
    }

    pub(super) fn abort_mining(&mut self, session: &Session<'_>, pos: [i32; 3]) -> io::Result<()> {
        self.mining = None;
        if let Some(handler) = session.world.block_damage_abort_events.clone() {
            let actor = session.slot.actor();
            session
                .slot
                .on_owner(&session.world.live, move || handler(actor, pos))?;
        }
        Ok(())
    }

    pub(super) fn stop_mining(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let Some(mut dig) = self.mining.take() else {
            return Ok(false);
        };
        if pos != dig.pos {
            self.mining = Some(dig);
            return Ok(false);
        }
        if self.progress(session, &dig)? >= 0.7 {
            return self.harvest(session, dig);
        }
        dig.delayed = true;
        self.mining = Some(dig);
        Ok(true)
    }

    pub(super) fn tick_mining(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(dig) = self.mining.as_ref() else {
            return Ok(());
        };
        if !self.in_reach(dig.pos) || session.view.block(dig.pos).as_ref() != Some(&dig.state) {
            let pos = dig.pos;
            self.abort_mining(session, pos)?;
            return session.correct(pos);
        }
        if dig.delayed && self.progress(session, dig)? >= 1.0 {
            let dig = self.mining.take().unwrap();
            let pos = dig.pos;
            if !self.harvest(session, dig)? {
                session.correct(pos)?;
            }
        }
        Ok(())
    }

    fn harvest(&mut self, session: &mut Session<'_>, dig: Dig) -> io::Result<bool> {
        let registry = session.registry;
        let state = registry
            .chunk_metadata(&dig.state)
            .ok_or_else(|| invalid("unknown block"))?;
        // ServerPlayerGameMode checks the held tool before wear. Only an
        // eligible harvest reaches Block.playerDestroy and its exhaustion.
        let (tool, wear, _) = self.mining_tool(registry, &dig.state)?;
        let eligible = !state.requires_correct_tool || tool.correct_for_drops;
        let replacement = if state.has_fluid {
            "minecraft:water"
        } else {
            "minecraft:air"
        };
        let mined = dig.state.name().to_string_lossy();
        let disarm = mined == crate::redstone::tripwire::WIRE
            && self.inventory[self.selected]
                .as_ref()
                .is_some_and(|i| i.id == "minecraft:shears");
        let broken = registry.block_id(&dig.state);
        // TurtleEggBlock.playerDestroy restores the remaining clutch,
        // preserving the shared hatch stage. Creative skips playerDestroy.
        let replacement = if self.abilities.mode == GameMode::Survival
            && eligible
            && *dig.state.name() == world::farming::turtle::EGGS
            && world::farming::turtle::count(&dig.state) > 1
        {
            let count = world::farming::turtle::count(&dig.state) - 1;
            dig.state.clone().with_property("eggs", count.to_string())
        } else if mined == "minecraft:ice"
            && ice_melts(
                registry,
                session
                    .view
                    .block(crate::redstone::offset(dig.pos, 0))
                    .as_ref(),
                self.abilities.mode,
                self.inventory[self.selected]
                    .as_ref()
                    .is_some_and(|item| item.enchantment("minecraft:silk_touch") > 0),
                session.world.water_evaporates(),
            )
        {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new(replacement)
        };
        if !session.world.compare_and_set(
            &session.view,
            dig.pos,
            dig.state,
            replacement,
            session.slot,
            if self.abilities.mode == GameMode::Survival {
                events::Action::Harvest(self.inventory[self.selected].clone())
            } else if disarm {
                events::Action::Disarm
            } else {
                events::Action::Break
            },
        )? {
            return Ok(false);
        }
        if disarm {
            session.world.player_game_event(
                session.slot.id,
                dig.pos.map(|axis| f64::from(axis) + 0.5),
                "minecraft:shear",
            )?;
        }
        if let Some(id) = broken {
            session
                .world
                .effects
                .level_event_except(dig.pos, 2001, id, Some(session.slot.id));
        }
        if self.abilities.mode == GameMode::Survival && eligible {
            self.stats.increment(session, statistics::MINED, &mined, 1);
            self.exhaust(session, "BLOCK_MINED", 0.005)?;
        }
        let wear = if disarm {
            1
        } else if state.destroy_speed != 0.0 {
            wear
        } else {
            0
        };
        if self.abilities.mode == GameMode::Survival && wear > 0 {
            let stack = self.inventory[self.selected].as_ref().unwrap();
            let max = stack.metadata(registry).map_or(0, |item| item.max_damage);
            if self.wear_and_break(session, self.selected, wear, max)? {
                session.flush()?;
                self.send_slot(session.conn, registry, self.selected)?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn with_mining_session(
        run: impl FnOnce(
            &mut Player,
            &mut Session<'_>,
            std::sync::mpsc::Receiver<Vec<Item>>,
        ) -> io::Result<()>,
    ) -> io::Result<()> {
        with_event_session(PlaySettings::default(), run)
    }

    pub(in crate::play::game) fn with_event_session(
        mut settings: PlaySettings,
        run: impl FnOnce(
            &mut Player,
            &mut Session<'_>,
            std::sync::mpsc::Receiver<Vec<Item>>,
        ) -> io::Result<()>,
    ) -> io::Result<()> {
        use crate::loot::{LootTables, VANILLA_LOOT};
        use std::io::Cursor;

        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::configured(dir.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let (send, drops) = std::sync::mpsc::channel();
        world.block_drop_events = Some(Arc::new(move |_, items| {
            send.send(
                items
                    .iter()
                    .filter_map(|item| item.item().cloned())
                    .collect(),
            )
            .unwrap();
            crate::play::BlockDropReply::Keep
        }));
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        if settings.game_events.is_some() {
            world.time = Some(time.clone());
            world.install_circuit(false, 1_000_000, None);
            world.install_mobs(
                dir.path(),
                registry.clone(),
                roster.entities(),
                &settings,
                false,
            )?;
        }
        let profile = Profile {
            name: "Miner".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        settings.install_food_controls(roster.entities());
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.revisions.insert(CENTER, 0);
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        run(&mut player, &mut session, drops)?;
        drop(session);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn lane_b_mining_and_harvest_use_the_held_tool_patch() -> io::Result<()> {
        use crate::nbt::{Compound, Tag};

        with_mining_session(|player, session, _| {
            let stone = BlockState::new("minecraft:stone");
            let mut tool = Item::new("minecraft:iron_pickaxe", 1)?;
            tool.insert_patch_component("!minecraft:tool", Tag::Compound(Compound::new()));
            player.inventory[player.selected] = Some(tool);
            let (result, wear, _) = player.mining_tool(session.registry, &stone)?;
            assert_eq!(result, MiningResult::default());
            assert_eq!(wear, 0);
            let loot = session.world.loot.as_ref().unwrap();
            let held = || player.inventory[player.selected].as_ref();
            assert_eq!(loot.drops(session.registry, &stone, held()), Some(vec![]));

            let mut tool = Item::new("minecraft:iron_pickaxe", 1)?;
            let rule = [
                ("blocks", Tag::String("#minecraft:mineable/pickaxe".into())),
                ("speed", Tag::Float(13.0f32.to_bits())),
                ("correct_for_drops", Tag::Byte(1)),
            ]
            .into_iter()
            .collect();
            let component = [("rules", Tag::List(vec![Tag::Compound(rule)]))]
                .into_iter()
                .collect();
            tool.insert_patch_component("minecraft:tool", Tag::Compound(component));
            player.inventory[player.selected] = Some(tool);
            let (result, wear, _) = player.mining_tool(session.registry, &stone)?;
            assert_eq!(result.speed, 13.0);
            assert!(result.correct_for_drops);
            assert_eq!(wear, 1);
            let drops = loot.drops(
                session.registry,
                &stone,
                player.inventory[player.selected].as_ref(),
            );
            assert_eq!(drops, Some(vec![Item::new("minecraft:cobblestone", 1)?]));
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the Canvas registry and loot snapshots"]
    fn gameplay_block_damage_veto_and_instant_override() -> io::Result<()> {
        let pos = [40, 65, 40];
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let settings = PlaySettings {
            block_damage_events: Some(Arc::new(move |event| {
                assert_eq!(event.pos, pos);
                assert!(!event.instant);
                (calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) != 0).then_some(true)
            })),
            ..Default::default()
        };
        with_event_session(settings, move |player, session, _drops| {
            player.abilities = PlayerAbilities::new(GameMode::Survival);
            let stone = BlockState::new("minecraft:stone");
            assert!(session.world.set_block(&session.view, pos, stone.clone())?);
            assert!(!player.start_mining(session, pos)?);
            assert!(player.mining.is_none());
            assert_eq!(session.view.block(pos), Some(stone));
            assert!(player.start_mining(session, pos)?);
            assert_eq!(
                session.view.block(pos),
                Some(BlockState::new("minecraft:air"))
            );
            Ok(())
        })
    }

    fn break_block(
        player: &mut Player,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<()> {
        let state = session.view.block(pos).unwrap();
        assert!(player.harvest(
            session,
            Dig {
                pos,
                state,
                started: 0,
                delayed: false
            }
        )?);
        assert_eq!(
            session.view.block(pos),
            Some(BlockState::new("minecraft:air"))
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry and loot snapshots"]
    fn tripwire_disarm_wears_and_breaks_survival_shears_only() -> io::Result<()> {
        with_mining_session(|player, session, drops| {
            session.world.install_circuit(false, 1_000_000, None);
            let wire = BlockState::new(crate::redstone::tripwire::WIRE)
                .with_property("attached", "false")
                .with_property("disarmed", "false")
                .with_property("powered", "false")
                .with_property("north", "false")
                .with_property("south", "false")
                .with_property("east", "true")
                .with_property("west", "true");
            let max = session
                .registry
                .item_metadata(
                    session
                        .registry
                        .id("minecraft:item", "minecraft:shears")
                        .unwrap(),
                )
                .unwrap()
                .max_damage;
            let pos = [42, 64, 40];
            let hooks = [[41, 64, 40], [43, 64, 40]];
            for (hook, support, facing) in [
                (hooks[0], [40, 64, 40], "east"),
                (hooks[1], [44, 64, 40], "west"),
            ] {
                assert!(session.world.set_block(
                    &session.view,
                    support,
                    BlockState::new("minecraft:stone")
                )?);
                let hook_state = BlockState::new(crate::redstone::tripwire::HOOK)
                    .with_property("attached", "false")
                    .with_property("powered", "false")
                    .with_property("facing", facing);
                assert!(session.world.set_block(&session.view, hook, hook_state)?);
            }
            let mut shears = Item::new("shears", 1)?;
            shears.set_damage(max - 2)?;
            player.inventory[player.selected] = Some(shears);
            for (mode, remaining) in [
                (GameMode::Survival, Some(1)),
                (GameMode::Creative, Some(1)),
                (GameMode::Survival, None),
            ] {
                player.abilities = PlayerAbilities::new(mode);
                assert!(session.world.set_block(&session.view, pos, wire.clone())?);
                for hook in hooks {
                    assert!(
                        session
                            .view
                            .block(hook)
                            .unwrap()
                            .property("attached")
                            .is_some_and(|v| *v == "true")
                    );
                }
                break_block(player, session, pos)?;
                for hook in hooks {
                    let state = session.view.block(hook).unwrap();
                    assert!(state.property("powered").is_some_and(|v| *v == "false"));
                    assert!(state.property("attached").is_some_and(|v| *v == "false"));
                }
                assert_eq!(
                    player.inventory[player.selected]
                        .as_ref()
                        .map(|stack| max - stack.damage()),
                    remaining,
                );
                let items = drops.try_recv().unwrap();
                if mode == GameMode::Survival {
                    assert_eq!(items, [Item::new("string", 1)?]);
                } else {
                    assert!(items.is_empty());
                }
            }
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the Canvas registry and loot snapshots"]
    fn piston_head_removes_its_base_and_drops_once_only_in_survival() -> io::Result<()> {
        use crate::redstone::piston;
        with_mining_session(|player, session, drops| {
            let base = [47, 64, 40];
            let arm = [48, 64, 40];
            let air = BlockState::new("minecraft:air");
            for (sticky, name) in [(false, piston::NORMAL), (true, piston::STICKY)] {
                for mode in [GameMode::Survival, GameMode::Creative] {
                    player.abilities = PlayerAbilities::new(mode);
                    assert!(
                        session.world.set_block(
                            &session.view,
                            base,
                            BlockState::new(name)
                                .with_property("extended", "true")
                                .with_property("facing", "east"),
                        )?
                    );
                    assert!(session.world.set_block(
                        &session.view,
                        arm,
                        piston::head(sticky, 5, false)
                    )?);
                    break_block(player, session, arm)?;
                    assert_eq!(session.view.block(base), Some(air.clone()));
                    let items = drops.try_recv().unwrap();
                    if mode == GameMode::Survival {
                        assert_eq!(items, [Item::new(name, 1)?]);
                    } else {
                        assert!(items.is_empty());
                    }
                    assert!(drops.try_recv().is_err());
                }
            }

            // An upward-facing head at the build floor has no possible base.
            player.abilities = PlayerAbilities::new(GameMode::Survival);
            let orphan = [47, -64, 40];
            assert!(session.world.set_block(
                &session.view,
                orphan,
                piston::head(false, 1, false)
            )?);
            break_block(player, session, orphan)?;
            assert!(drops.try_recv().unwrap().is_empty());
            Ok(())
        })
    }

    #[test]
    fn ice_checks_support_game_mode_dimension_and_silk_touch() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        for (below, mode, silk, evaporates, melts) in [
            ("stone", GameMode::Survival, false, false, true),
            ("water", GameMode::Survival, false, false, true),
            ("lava", GameMode::Survival, false, false, true),
            ("air", GameMode::Survival, false, false, false),
            ("stone", GameMode::Creative, false, false, false),
            ("stone", GameMode::Survival, true, false, false),
            ("stone", GameMode::Survival, false, true, false),
        ] {
            let support = BlockState::new(format!("minecraft:{below}"));
            assert_eq!(
                ice_melts(&registry, Some(&support), mode, silk, evaporates),
                melts
            );
        }
    }

    #[test]
    #[ignore = "requires the Canvas registry and loot snapshots"]
    fn ordinary_ice_melts_only_above_solid_or_liquid_in_survival() -> io::Result<()> {
        with_mining_session(|player, session, _drops| {
            player.abilities = PlayerAbilities::new(GameMode::Survival);
            let pos = [42, 66, 40];
            let base = crate::redstone::offset(pos, 0);
            for (below, melts) in [
                ("minecraft:stone", true),
                ("minecraft:water", true),
                ("minecraft:lava", true),
                ("minecraft:air", false),
            ] {
                session
                    .world
                    .set_block(&session.view, base, BlockState::new(below))?;
                let state = BlockState::new("minecraft:ice");
                assert!(session.world.set_block(&session.view, pos, state.clone())?);
                assert!(player.harvest(
                    session,
                    Dig {
                        pos,
                        state,
                        started: 0,
                        delayed: false
                    }
                )?);
                let expected = if melts {
                    BlockState::new("minecraft:water").with_property("level", "0")
                } else {
                    BlockState::new("minecraft:air")
                };
                assert_eq!(session.view.block(pos), Some(expected));
            }
            Ok(())
        })
    }

    #[test]
    fn break_speed_modifiers_use_java_float_order() {
        assert_eq!(progress(1., -1., true, true), 0.);
        assert!(progress(1., 0., true, true).is_infinite());
        assert_eq!(progress(1., 1.5, false, true), 1f32 / 1.5 / 100.);
        assert_eq!(
            progress(
                crate::enchantments::Passives::default().mining_speed(6., true),
                1.5,
                true,
                false
            ),
            6f32 * 0.2 / 5. / 1.5 / 30.
        );
    }
}
