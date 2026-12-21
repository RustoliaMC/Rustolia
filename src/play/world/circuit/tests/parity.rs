use super::*;
use crate::redstone::placement;

#[test]
fn experiment_feature_sources_and_canvas_precedence() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let paper = root.join("paper-world.yml");
    for (name, expected) in [
        ("VANILLA", RedstoneImplementation::Experimental),
        ("EIGENCRAFT", RedstoneImplementation::Eigencraft),
        (
            "ALTERNATE_CURRENT",
            RedstoneImplementation::AlternateCurrent(UpdateOrder::default()),
        ),
    ] {
        std::fs::write(
            &paper,
            format!(
                "misc:\n  redstone-implementation: {name}\nenabled_features: [minecraft:redstone_experiments]\n"
            ),
        )?;
        assert_eq!(alternate_current::startup(root), expected);
    }
    let pack = root.join("datapacks/dust");
    std::fs::create_dir_all(&pack)?;
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"dust","min_format":[121,0],"max_format":[121,1]},"features":{"enabled":["minecraft:redstone_experiments"]}}"#,
    )?;
    assert!(!features::redstone_experiments(root, root, &[]));
    assert!(features::redstone_experiments(
        root,
        root,
        &["file/dust".into()]
    ));

    let level = tempfile::tempdir()?;
    let mut data = Compound::new();
    data.insert("version", Tag::Int(19133));
    data.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
    let mut version = Compound::new();
    version.insert("Id", Tag::Int(crate::chunk::DATA_VERSION));
    data.insert("Version", Tag::Compound(version));
    data.insert(
        "enabled_features",
        Tag::List(vec![Tag::String("minecraft:redstone_experiments".into())]),
    );
    let mut document = Compound::new();
    document.insert("Data", Tag::Compound(data));
    crate::level::LevelMetadata::from_nbt(document)?.write_new(level.path().join("level.dat"))?;
    assert!(features::redstone_experiments(
        level.path(),
        level.path(),
        &[]
    ));
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn live_experiment_drains_once_in_source_order() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let (world, executor) = with_events(
        tmp.path(),
        false,
        Some(Arc::new(move |event| {
            log.lock()
                .unwrap()
                .push((event.pos, event.old_current, event.new_current));
            event.new_current
        })),
    );
    let view = manual_view(&world);
    let positions = [
        [63, 64, 40],
        [64, 64, 40],
        [65, 64, 40],
        [64, 64, 39],
        [64, 64, 41],
    ];
    for pos in positions {
        assert!(world.set_block(&view, pos, BlockState::new("minecraft:redstone_wire"))?);
    }
    let pulse = || -> io::Result<Vec<_>> {
        let source = [62, 64, 40];
        assert!(world.set_block(&view, source, BlockState::new("minecraft:redstone_block"))?);
        events.lock().unwrap().clear();
        assert!(world.set_block(&view, source, BlockState::new("minecraft:air"))?);
        for pos in positions {
            assert_eq!(property(&view, pos, "power"), "0");
        }
        Ok(std::mem::take(&mut *events.lock().unwrap()))
    };
    let vanilla = pulse()?;
    world.circuit.get().unwrap().enable_redstone_experiments();
    let expected = positions
        .into_iter()
        .zip([15, 14, 13, 13, 13])
        .map(|(pos, power)| (pos, power, 0))
        .collect::<Vec<_>>();
    assert_ne!(vanilla, expected);
    assert_eq!(pulse()?, expected);
    assert_eq!(pulse()?, expected);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_side_input_and_repeater_trace() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let (world, executor) = start(tmp.path(), false);
    let view = manual_view(&world);
    let rear = [62, 64, 40];
    let side = [64, 64, 37];
    let comparator = [64, 64, 40];
    let repeater = [66, 64, 40];
    for (pos, state) in [
        (comparator, placement::comparator(-90.)),
        (repeater, placement::repeater(-90.)),
        (rear, floor("minecraft:lever")),
        (side, floor("minecraft:lever")),
    ] {
        assert!(world.set_block(&view, pos, state)?);
    }
    for pos in [[63, 64, 40], [64, 64, 38], [64, 64, 39], [65, 64, 40]] {
        assert!(world.set_block(&view, pos, BlockState::new("minecraft:redstone_wire"))?);
    }
    for order in UpdateOrder::ALL {
        set_alternate_current(&world, order);
        for (pos, expected) in [
            (rear, 15),
            (side, 15),
            (comparator, 1),
            (rear, 0),
            (side, 0),
            (comparator, 0),
        ] {
            interact(&world, &view, pos);
            advance(&world, 4);
            assert_eq!(output(&view, comparator), expected, "{order:?} {pos:?}");
            assert_eq!(property(&view, [65, 64, 40], "power"), expected.to_string());
            assert_eq!(
                property(&view, repeater, "powered"),
                (expected != 0).to_string()
            );
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

// Commit all cells before delivering the first notification, like a captured
// multi-block edit. The two columns straddle the x=64 seam.
fn batch(world: &World, edits: Vec<(Pos, BlockState)>) -> io::Result<()> {
    let circuits = world.circuit.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| {
        let sim = circuits.get().unwrap();
        let mut actions = Vec::new();
        for (pos, state) in edits {
            let id = sim.registry.block_id(&state).unwrap();
            actions.push(Action::Changed(pos, sim.read(chunks, pos)));
            sim.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, id)?;
        }
        sim.apply(chunks, ground.get().unwrap(), &actions, None)?;
        Ok(())
    })?
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_doors_trapdoor_and_gate_batch() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let mut edits = Vec::new();
    for (x, hinge) in [(63, "left"), (64, "right")] {
        for (y, half) in [(64, "lower"), (65, "upper")] {
            edits.push((
                [x, y, 40],
                BlockState::new("minecraft:oak_door")
                    .with_property("hinge", hinge)
                    .with_property("half", half)
                    .with_property("facing", "north")
                    .with_property("open", "false")
                    .with_property("powered", "false"),
            ));
        }
    }
    edits.push((
        [63, 64, 44],
        BlockState::new("minecraft:oak_trapdoor")
            .with_property("facing", "west")
            .with_property("open", "false")
            .with_property("half", "top")
            .with_property("powered", "false")
            .with_property("waterlogged", "false"),
    ));
    edits.push((
        [64, 64, 44],
        BlockState::new("minecraft:oak_fence_gate")
            .with_property("facing", "east")
            .with_property("open", "false")
            .with_property("powered", "false")
            .with_property("in_wall", "false"),
    ));
    let devices = edits.clone();
    batch(&world, edits)?;
    for x in [62, 65] {
        for z in [40, 44] {
            assert!(world.set_block(
                &view,
                [x, 64, z],
                BlockState::new("minecraft:redstone_wire")
            )?);
        }
    }
    for order in UpdateOrder::ALL {
        set_alternate_current(&world, order);
        for on in [true, false, true, false] {
            let name = if on {
                "minecraft:redstone_block"
            } else {
                "minecraft:air"
            };
            batch(
                &world,
                [[61, 64, 40], [66, 64, 40], [66, 64, 44], [61, 64, 44]]
                    .map(|pos| (pos, BlockState::new(name)))
                    .to_vec(),
            )?;
            for (pos, state) in &devices {
                let expected = state
                    .clone()
                    .with_property("powered", on.to_string())
                    .with_property("open", on.to_string());
                assert_eq!(view.block(*pos), Some(expected), "{order:?} {pos:?}");
            }
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_pinned_seam_retries_both_edges() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    for x in 62..=66 {
        assert!(world.set_block(
            &view,
            [x, 64, 40],
            BlockState::new("minecraft:redstone_wire")
        )?);
    }
    for order in UpdateOrder::ALL {
        set_alternate_current(&world, order);
        for on in [true, false] {
            let token = world.call(CENTER, |chunks| {
                chunks.get_mut(&EDGE).unwrap().begin_write()
            })?;
            let name = if on {
                "minecraft:redstone_block"
            } else {
                "minecraft:air"
            };
            batch(&world, vec![([61, 64, 40], BlockState::new(name))])?;
            assert_eq!(
                property(&view, [64, 64, 40], "power"),
                if on { "0" } else { "13" }
            );
            drop(token);
            let circuits = world.circuit.clone();
            let ground = world.ground.clone();
            world.call(CENTER, move |chunks| {
                let mut retry =
                    std::mem::take(&mut chunks.get_mut(&EDGE).unwrap().circuit.deferred);
                retry.sort_unstable();
                circuits
                    .get()
                    .unwrap()
                    .run_active(chunks, ground.get().unwrap(), vec![EDGE], retry)
            })??;
            for x in 62..=66 {
                assert_eq!(
                    property(&view, [x, 64, 40], "power"),
                    (if on { 77 - x } else { 0 }).to_string(),
                    "{order:?} {x}"
                );
            }
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

fn timed(path: &Path) -> io::Result<(World, Executor)> {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(path, TickRate::new(20.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        path,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(path, &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    Ok((world, executor))
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_quasi_power_zero_tick_and_breakage() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = timed(dir.path())?;
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        world.registry.clone().unwrap(),
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let view = manual_view(&world);
    let settle = || -> io::Result<()> {
        let live = world.live.clone();
        let circuit = world.circuit.clone();
        let mobs = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| {
            let sim = circuit.get().unwrap();
            let mobs = mobs.get().unwrap();
            let ground = ground.get().unwrap();
            sim.piston_events(chunks, &live, mobs, ground)?;
            for tick in 0..3 {
                sim.piston_motion(chunks, &live, mobs, ground, tick)?;
            }
            Ok(())
        })?
    };
    let base = [42, 64, 40];
    let front = [43, 64, 40];
    let two = [44, 64, 40];
    let source = [40, 65, 40];
    for (pos, name) in [
        ([41, 64, 40], "minecraft:glass"),
        ([41, 65, 40], "minecraft:redstone_wire"),
    ] {
        assert!(world.set_block(&view, pos, BlockState::new(name))?);
    }
    let power = |on| {
        batch(
            &world,
            vec![(
                source,
                BlockState::new(if on {
                    "minecraft:redstone_block"
                } else {
                    "minecraft:air"
                }),
            )],
        )
    };
    for order in UpdateOrder::ALL {
        set_alternate_current(&world, order);
        for sticky in [false, true] {
            batch(
                &world,
                vec![
                    (base, crate::redstone::piston::body(sticky, 5, false)),
                    (front, BlockState::new("minecraft:stone")),
                    (two, BlockState::new("minecraft:redstone_wire")),
                ],
            )?;
            power(true)?;
            power(false)?;
            settle()?;
            assert_eq!(property(&view, base, "extended"), "false");
            assert_eq!(*view.block(two).unwrap().name(), "minecraft:redstone_wire");
            power(true)?;
            settle()?;
            assert_eq!(property(&view, base, "extended"), "true", "{order:?}");
            assert_eq!(*view.block(front).unwrap().name(), "minecraft:piston_head");
            assert_eq!(*view.block(two).unwrap().name(), "minecraft:stone");
            power(false)?;
            settle()?;
            assert_eq!(property(&view, base, "extended"), "false");
            assert_eq!(
                *view.block(front).unwrap().name(),
                if sticky {
                    "minecraft:stone"
                } else {
                    "minecraft:air"
                }
            );
            assert_eq!(
                *view.block(two).unwrap().name(),
                if sticky {
                    "minecraft:air"
                } else {
                    "minecraft:stone"
                }
            );
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

const IMPULSE: &str = "minecraft:command_block";
const CHAIN: &str = "minecraft:chain_command_block";
const REPEATING: &str = "minecraft:repeating_command_block";

fn device(
    world: &World,
    pos: Pos,
    mode: &'static str,
    facing: &'static str,
    conditional: bool,
    auto: bool,
    input: &'static str,
) -> io::Result<()> {
    let circuits = world.circuit.clone();
    world.call(CENTER, move |chunks| {
        let sim = circuits.get().unwrap();
        let block = BlockState::new(mode)
            .with_property("facing", facing)
            .with_property("conditional", conditional.to_string());
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        sim.write(loaded, pos, sim.registry.block_id(&block).unwrap())?;
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(IMPULSE.into()));
        fields.insert("Command", Tag::String(input.into()));
        fields.insert("auto", Tag::Byte(i8::from(auto)));
        fields.insert(
            "UpdateLastExecution",
            Tag::Byte(i8::from(mode != REPEATING)),
        );
        fields.insert("SuccessCount", Tag::Int(0));
        Arc::make_mut(&mut loaded.chunk.write().unwrap()).install_template_record(pos, fields)?;
        sim.sample_command(chunks, pos)
    })?
}

fn fields(view: &View, pos: Pos) -> Compound {
    view.chunk(chunk(pos))
        .unwrap()
        .tile_record(pos, IMPULSE)
        .unwrap()
        .clone()
}

#[test]
#[ignore = "uses the assembled block registry"]
fn saved_impulse_follows_turns_skips_and_chain_limit() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    let dir = tempfile::tempdir()?;
    let (world, executor) = timed(dir.path())?;
    let time = world.time.as_ref().unwrap();
    time.edit_rules(
        &world,
        0,
        vec![(Rule::MaxCommandSequenceLength, Value::Int(5))],
        false,
    )?;
    let view = manual_view(&world);
    let root = [64, 64, 40];
    let source = [64, 64, 39];
    device(&world, root, IMPULSE, "west", false, false, "root")?;
    device(&world, [63, 64, 40], CHAIN, "west", true, true, "fail")?;
    device(&world, [62, 64, 40], CHAIN, "west", true, true, "blocked")?;
    device(
        &world,
        [61, 64, 40],
        CHAIN,
        "south",
        false,
        false,
        "inactive",
    )?;
    device(&world, [61, 64, 41], CHAIN, "east", false, true, "turn")?;
    device(&world, [62, 64, 41], CHAIN, "east", true, true, "pass")?;
    device(&world, [63, 64, 41], CHAIN, "east", true, true, "over")?;
    assert!(world.set_block(&view, source, floor("minecraft:lever"))?);
    interact(&world, &view, source);
    interact(&world, &view, source);
    assert_eq!(delay(&view, root), Some(1));
    assert_eq!(fields(&view, root).get("powered"), Some(&Tag::Byte(0)));
    advance(&world, 1);
    let mut log = Vec::new();
    world.run_block_commands(time, |_, input, _| {
        log.push(input.to_owned());
        if input == "fail" {
            Err(io::Error::other("failed"))
        } else {
            Ok("ok".into())
        }
    });
    assert_eq!(log, ["root", "fail", "turn", "pass"]);
    assert_eq!(
        fields(&view, [62, 64, 40]).get("conditionMet"),
        Some(&Tag::Byte(0))
    );
    assert_eq!(
        fields(&view, [62, 64, 41]).get("conditionMet"),
        Some(&Tag::Byte(1))
    );
    assert_eq!(
        fields(&view, [63, 64, 40]).get("LastOutput"),
        Some(&Tag::String("failed".into()))
    );
    assert_eq!(command_block::signal(&fields(&view, root)), 1);
    advance(&world, 2);
    world.run_block_commands(time, |_, _, _| panic!("duplicate impulse"));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn repeating_deadlines_and_comparator_updates() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = timed(dir.path())?;
    let view = manual_view(&world);
    let root = [66, 64, 40];
    let diode = [67, 64, 40];
    let lever = [65, 64, 40];
    device(&world, root, REPEATING, "north", false, false, "repeat")?;
    assert!(world.set_block(&view, diode, placement::comparator(-90.))?);
    assert!(world.set_block(&view, lever, floor("minecraft:lever"))?);
    interact(&world, &view, lever);
    let mut calls = 0;
    for i in 0..6 {
        advance(&world, 1);
        world.run_block_commands(world.time.as_ref().unwrap(), |_, input, _| {
            assert_eq!(input, "repeat");
            calls += 1;
            if i < 3 {
                Ok("ok".into())
            } else {
                Err(io::Error::other("failed"))
            }
        });
        assert_eq!(calls, i + 1);
        assert!(fields(&view, root).get("LastExecution").is_none());
        assert_eq!(delay(&view, root), Some(1));
        if i == 2 || i == 5 {
            assert_eq!(output(&view, diode), u8::from(i == 2));
        }
    }
    interact(&world, &view, lever);
    advance(&world, 2);
    world.run_block_commands(world.time.as_ref().unwrap(), |_, _, _| panic!("unpowered"));
    assert_eq!(delay(&view, root), None);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn native_dispatch_local_coordinates_selectors_and_permissions_without_players() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let host = crate::play::LocalServer::start(dir.path(), 0, registry)?;
    let world = &host.world;
    let view = manual_view(world);
    host.world_command("summon cow 41 64 42")?;
    device(
        world,
        [40, 64, 40],
        IMPULSE,
        "east",
        false,
        true,
        "/minecraft:setblock ^ ^ ^5 gold_block",
    )?;
    device(
        world,
        [41, 64, 40],
        CHAIN,
        "east",
        true,
        true,
        "kill @e[type=cow,limit=1]",
    )?;
    device(world, [42, 64, 40], CHAIN, "east", true, true, "stop")?;
    device(
        world,
        [43, 64, 40],
        CHAIN,
        "east",
        false,
        true,
        "gamemode creative @p",
    )?;
    let circuits = world.circuit.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| {
        circuits
            .get()
            .unwrap()
            .run_active(chunks, ground.get().unwrap(), vec![CENTER], Vec::new())
    })??;
    time::run_cart_commands(&host.worlds, &host.roster, &host.time);
    assert_eq!(
        *view.block([45, 64, 40]).unwrap().name(),
        "minecraft:gold_block"
    );
    let killed = fields(&view, [41, 64, 40]);
    assert_eq!(command_block::signal(&killed), 1, "{killed:?}");
    assert_eq!(
        killed.get("LastOutput"),
        Some(&Tag::String("Killed Cow".into()))
    );
    for pos in [[42, 64, 40], [43, 64, 40]] {
        let failed = fields(&view, pos);
        assert_eq!(command_block::signal(&failed), 0);
        assert!(failed.get("LastOutput").is_some(), "{failed:?}");
    }
    assert!(!host.shutdown_requested());
    drop(view);
    host.shutdown()
}

#[test]
#[ignore = "uses the assembled block registry"]
fn datapack_activates_live_and_chunk_wire_networks() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    // Claim the disposable world before installing a local data pack.
    let (world, executor) = start(tmp.path(), false);
    executor.shutdown().unwrap();
    drop(world);
    let pack = tmp.path().join("datapacks/dust");
    std::fs::create_dir_all(&pack)?;
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"dust","min_format":[121,0],"max_format":[121,1]},"features":{"enabled":["minecraft:redstone_experiments"]}}"#,
    )?;
    let (world, executor) = start(tmp.path(), false);
    let sim = world.circuit.get().unwrap();
    assert_eq!(
        *sim.redstone_implementation.read().unwrap(),
        RedstoneImplementation::Experimental
    );
    let view = manual_view(&world);
    let start = [65, 64, 40];
    for x in 65..=67 {
        assert!(world.set_block(
            &view,
            [x, 64, 40],
            BlockState::new("minecraft:redstone_wire")
        )?);
    }
    let mut data = view.chunk(EDGE).unwrap();
    let chunk = Arc::make_mut(&mut data);
    let mut trace = Vec::new();
    chunk.update_wire_network(
        &sim.registry,
        start,
        world.redstone_experiments,
        |pos| if pos == start { 15 } else { 0 },
        |_, power| {
            trace.push(power);
            power
        },
    )?;
    assert_eq!(trace, [15, 14, 13]);
    assert_eq!(
        chunk
            .block(67, 64, 40)
            .unwrap()
            .property("power")
            .unwrap()
            .to_string_lossy(),
        "13"
    );
    let lamp = [68, 64, 40];
    assert!(world.set_block(&view, lamp, BlockState::new("minecraft:redstone_lamp"))?);
    assert!(world.set_block(
        &view,
        [64, 64, 40],
        BlockState::new("minecraft:redstone_block")
    )?);
    assert_eq!(property(&view, lamp, "lit"), "true");
    assert!(world.set_block(&view, [67, 64, 40], BlockState::new("minecraft:air"))?);
    advance(&world, 4);
    assert_eq!(property(&view, lamp, "lit"), "false");
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn pending_impulse_survives_reload_and_cycle_executes_once() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = [66, 64, 40];
    {
        let (world, executor) = timed(dir.path())?;
        let view = manual_view(&world);
        device(&world, root, IMPULSE, "east", false, true, "root")?;
        device(&world, [67, 64, 40], CHAIN, "east", false, true, "out")?;
        device(&world, [68, 64, 40], CHAIN, "west", false, true, "back")?;
        assert_eq!(delay(&view, root), Some(1));
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
    }
    let (world, executor) = timed(dir.path())?;
    let view = manual_view(&world);
    advance(&world, 1);
    let mut log = Vec::new();
    world.run_block_commands(world.time.as_ref().unwrap(), |_, input, _| {
        log.push(input.to_string());
        Ok("done".into())
    });
    assert_eq!(log, ["root", "out", "back"]);
    assert_eq!(delay(&view, root), None);
    assert_eq!(fields(&view, root).get("SuccessCount"), Some(&Tag::Int(1)));
    assert!(fields(&view, root).get("LastExecution").is_some());
    executor.shutdown().unwrap();
    Ok(())
}
