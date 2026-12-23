use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::VANILLA_SNAPSHOT;
use std::sync::OnceLock;

mod observer;
mod order;
mod parity;
mod target;

fn start(path: &Path, disabled: bool) -> (World, Executor) {
    with_events(path, disabled, None)
}

fn with_events(path: &Path, disabled: bool, events: Option<RedstoneEvents>) -> (World, Executor) {
    static REGISTRY: OnceLock<Arc<RegistrySnapshot>> = OnceLock::new();
    let registry = REGISTRY
        .get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()))
        .clone();
    let (mut world, executor) = World::open(path, TickRate::new(80.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(path, registry, Default::default(), Default::default())
        .unwrap();
    world.install_circuit(disabled, 1_000_000, events);
    (world, executor)
}

fn floor(name: &str) -> BlockState {
    BlockState::new(name)
        .with_property("powered", "false")
        .with_property("face", "floor")
        .with_property("facing", "east")
}

fn property(view: &View, pos: Pos, key: &str) -> String {
    view.block(pos)
        .unwrap()
        .property(key)
        .unwrap()
        .to_string_lossy()
        .to_string()
}

fn interact(world: &World, view: &View, pos: Pos) {
    assert_eq!(
        world
            .use_switch(view, pos, &view.block(pos).unwrap(), 1, 0.)
            .unwrap(),
        SwitchUse::Consumed
    );
}

const BUTTON: Pos = [64, 64, 40];
const LAMP: Pos = [65, 64, 40];
const EDGE: ChunkPos = ChunkPos::new(4, 2);

// Live requests age immediately, even in a loaded border chunk which has
// never ticked. Freeze automatic time before scheduling the first one.
fn manual_view(world: &World) -> View {
    let (view, _) = world.watch(CENTER).unwrap();
    pause(world);
    view
}

fn pause(world: &World) {
    let control = world.live.control(CENTER).unwrap();
    if !control.is_frozen() {
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(CENTER, |_| ()).unwrap();
        world.call(CENTER, |_| ()).unwrap();
        assert!(control.is_frozen());
    }
}

fn advance(world: &World, count: usize) {
    pause(world);
    let circuits = world.circuit.clone();
    let ground = world.ground.clone();
    world
        .call(CENTER, move |chunks| {
            for _ in 0..count {
                circuits
                    .get()
                    .unwrap()
                    .run_active(chunks, ground.get().unwrap(), vec![EDGE], Vec::new())
                    .unwrap();
            }
        })
        .unwrap();
}

fn delay(view: &View, pos: Pos) -> Option<i32> {
    let key = chunk(pos);
    view.chunk(key)
        .unwrap()
        .block_ticks()
        .unwrap()
        .iter()
        .filter_map(|e| ticks::Tick::read(key, e))
        .find(|e| e.pos == pos)
        .map(|e| e.delay)
}

fn set_alternate_current(world: &World, order: UpdateOrder) {
    world
        .circuit
        .get()
        .unwrap()
        .set_redstone_implementation(RedstoneImplementation::AlternateCurrent(order));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses the assembled block registry"]
fn in_place_java_redstone_preserves_nbt_and_respects_editability_and_writers() -> io::Result<()> {
    use crate::level::MountedJava;
    use crate::storage::{Compression, RegionChunk, RegionFile, replace_inline};

    const LEVER: Pos = [-7, 64, 8];
    const WIRE: Pos = [-6, 64, 8];
    const LAMP: Pos = [-5, 64, 8];
    let center = chunk(LEVER);
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let lever = floor("minecraft:lever");
    let wire = BlockState::new("minecraft:redstone_wire")
        .with_property("east", "side")
        .with_property("west", "side")
        .with_property("north", "none")
        .with_property("south", "none")
        .with_property("power", "0");
    let lamp = BlockState::new("minecraft:redstone_lamp").with_property("lit", "false");

    for (config, implementation) in [
        ("vanilla", RedstoneImplementation::Vanilla),
        (
            "alternate-current",
            RedstoneImplementation::AlternateCurrent(UpdateOrder::HorizontalFirstOutward),
        ),
    ] {
        let root = tempfile::tempdir()?;
        let region = super::super::tests::java_world(root.path());
        std::fs::write(
            root.path().join("paper-world.yml"),
            format!(
                "misc:\n  redstone-implementation: {config}\n  alternate-current-update-order: horizontal_first_outward\n"
            ),
        )?;
        let mut data = RegionFile::open(&region, center.into())?
            .read_chunk(center)?
            .unwrap();
        for ([x, y, z], state) in [
            ([-7, 63, 8], BlockState::new("minecraft:stone")),
            (LEVER, lever.clone()),
            (WIRE, wire.clone()),
            (LAMP, lamp.clone()),
            ([-3, 64, 8], BlockState::new("minecraft:ender_chest")),
        ] {
            data.set_block(x, y, z, state).map_err(io::Error::other)?;
        }
        assert!(data.set_ender_chest(-3, 64, 8)?);
        let mut fields = data.into_nbt();
        fields.insert("foreign_chunk", Tag::Long(19));
        let Some(Tag::List(records)) = fields.get_mut("block_entities") else {
            panic!("missing block entity list");
        };
        let [Tag::Compound(chest)] = records.as_mut_slice() else {
            panic!("missing ender chest record");
        };
        chest.insert("foreign_block_entity", Tag::Int(26));
        replace_inline(
            &region,
            RegionChunk {
                chunk: center,
                timestamp: 125,
                compression: Compression::Gzip,
                bytes: &crate::nbt::write_file(&fields).map_err(io::Error::other)?,
            },
        )?;

        let mount = MountedJava::primary(root.path())?;
        let (mut world, executor) = World::open_java(mount, &PlaySettings::default())?;
        assert!(world.in_place_java() && world.copied());
        world.registry = Some(registry.clone());
        world.install_circuit(false, 1_000_000, None);
        assert_eq!(
            *world
                .circuit
                .get()
                .unwrap()
                .redstone_implementation
                .read()
                .unwrap(),
            implementation,
        );
        let (view, _) = world.watch(center)?;

        assert_eq!(
            world.use_switch(&view, LEVER, &lever, 1, 0.)?,
            SwitchUse::Stale
        );
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.call(center, move |chunks| {
            chunks.get_mut(&center).unwrap().editable = false;
        })?;
        assert_eq!(
            world.use_switch(&view, LEVER, &lever, 1, 0.)?,
            SwitchUse::Stale
        );
        let token = world.call(center, move |chunks| {
            let loaded = chunks.get_mut(&center).unwrap();
            loaded.editable = true;
            loaded.begin_write()
        })?;
        assert_eq!(
            world.use_switch(&view, LEVER, &lever, 1, 0.)?,
            SwitchUse::Stale
        );
        assert_eq!(view.changes()?.count(), 0);
        drop(token);

        assert_eq!(
            world.use_switch(&view, LEVER, &lever, 1, 0.)?,
            SwitchUse::Consumed
        );
        assert_eq!(property(&view, LEVER, "powered"), "true", "{config}");
        assert_eq!(property(&view, WIRE, "power"), "15", "{config}");
        assert_eq!(property(&view, LAMP, "lit"), "true", "{config}");
        world.save_chunks()?;
        let saved = RegionFile::open(&region, center.into())?
            .read_chunk(center)?
            .unwrap();
        for ([x, y, z], key, expected) in [
            (LEVER, "powered", "true"),
            (WIRE, "power", "15"),
            (LAMP, "lit", "true"),
        ] {
            assert_eq!(
                saved
                    .block(x, y, z)
                    .unwrap()
                    .property(key)
                    .unwrap()
                    .to_string_lossy(),
                expected,
                "{config}, {key}",
            );
        }
        let saved = saved.into_nbt();
        assert_eq!(saved.get("foreign_chunk"), fields.get("foreign_chunk"));
        assert_eq!(saved.get("block_entities"), fields.get("block_entities"));

        drop(view);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
fn alternate_current_resolves_paper_world_settings_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let dimension = dir.path().join("world");
    std::fs::create_dir(&config).unwrap();
    std::fs::create_dir(&dimension).unwrap();
    assert_eq!(
        alternate_current::startup(&dimension),
        RedstoneImplementation::Vanilla
    );
    std::fs::write(
        config.join("paper-world-defaults.yml"),
        "misc:\n  redstone-implementation: alternate-current\n  alternate-current-update-order: vertical_first_inward\n",
    )
    .unwrap();
    assert_eq!(
        alternate_current::startup(&dimension),
        RedstoneImplementation::AlternateCurrent(UpdateOrder::VerticalFirstInward),
    );
    let world_config = dimension.join("paper-world.yml");
    std::fs::write(
        &world_config,
        "misc:\n  alternate-current-update-order: HORIZONTAL_FIRST_INWARD\n",
    )
    .unwrap();
    assert_eq!(
        alternate_current::startup(&dimension),
        RedstoneImplementation::AlternateCurrent(UpdateOrder::HorizontalFirstInward),
    );
    std::fs::write(world_config, "misc:\n  redstone-implementation: VANILLA\n").unwrap();
    assert_eq!(
        alternate_current::startup(&dimension),
        RedstoneImplementation::Vanilla
    );
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_live_loop_and_line_drive_devices_across_owned_chunks() {
    const LEVER: Pos = [61, 64, 40];
    const REPEATER: Pos = [65, 64, 40];
    const OUTPUT_LAMP: Pos = [66, 64, 40];
    const INVERTER: Pos = [66, 65, 42];
    const LOOP: [Pos; 8] = [
        [62, 64, 40],
        [63, 64, 40],
        [64, 64, 40],
        [64, 64, 41],
        [64, 64, 42],
        [63, 64, 42],
        [62, 64, 42],
        [62, 64, 41],
    ];
    const BRANCH: Pos = [65, 64, 42];
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    assert_eq!(
        *world
            .circuit
            .get()
            .unwrap()
            .redstone_implementation
            .read()
            .unwrap(),
        RedstoneImplementation::Vanilla,
    );
    set_alternate_current(&world, UpdateOrder::HorizontalFirstOutward);
    let view = manual_view(&world);
    for (pos, state) in [
        (LEVER, floor("minecraft:lever")),
        (
            REPEATER,
            BlockState::new("minecraft:repeater")
                .with_property("delay", "1")
                .with_property("facing", "west")
                .with_property("locked", "false")
                .with_property("powered", "false"),
        ),
        (OUTPUT_LAMP, BlockState::new("minecraft:redstone_lamp")),
        ([66, 64, 42], BlockState::new("minecraft:stone")),
        (
            INVERTER,
            BlockState::new("minecraft:redstone_torch").with_property("lit", "true"),
        ),
    ] {
        assert!(world.set_block(&view, pos, state).unwrap());
    }
    interact(&world, &view, LEVER);
    for pos in LOOP.into_iter().chain([BRANCH]) {
        assert!(
            world
                .set_block(&view, pos, BlockState::new("minecraft:redstone_wire"))
                .unwrap()
        );
    }
    for (pos, power) in LOOP
        .into_iter()
        .zip(["15", "14", "13", "12", "11", "12", "13", "14"])
    {
        assert_eq!(property(&view, pos, "power"), power);
    }
    assert_eq!(property(&view, BRANCH, "power"), "10");
    advance(&world, 2);
    assert_eq!(property(&view, REPEATER, "powered"), "true");
    assert_eq!(property(&view, OUTPUT_LAMP, "lit"), "true");
    assert_eq!(property(&view, INVERTER, "lit"), "false");

    interact(&world, &view, LEVER);
    for pos in LOOP.into_iter().chain([BRANCH]) {
        assert_eq!(property(&view, pos, "power"), "0");
    }
    advance(&world, 6);
    assert_eq!(property(&view, REPEATER, "powered"), "false");
    assert_eq!(property(&view, OUTPUT_LAMP, "lit"), "false");
    assert_eq!(property(&view, INVERTER, "lit"), "true");

    interact(&world, &view, LEVER);
    advance(&world, 2);
    let air = BlockState::new("minecraft:air");
    assert!(world.set_block(&view, LOOP[1], air.clone()).unwrap());
    assert_eq!(property(&view, LOOP[2], "power"), "9");
    assert!(world.set_block(&view, LOOP[2], air).unwrap());
    advance(&world, 6);
    assert_eq!(property(&view, REPEATER, "powered"), "false");
    assert_eq!(property(&view, OUTPUT_LAMP, "lit"), "false");
    assert_eq!(property(&view, INVERTER, "lit"), "false");
    executor.shutdown().unwrap();
}

#[test]
fn alternate_current_physics_veto_uses_the_wire_as_the_source() -> io::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};

    const SOURCE: Pos = [41, 64, 40];
    const WIRE: Pos = [42, 64, 40];
    const LAMP: Pos = [43, 64, 40];
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), false);
    set_alternate_current(&world, UpdateOrder::HorizontalFirstOutward);
    let view = manual_view(&world);
    let lamp = BlockState::new("minecraft:redstone_lamp").with_property("lit", "false");
    let state = world.registry.as_ref().unwrap().block_id(&lamp).unwrap();
    assert!(world.set_block(&view, LAMP, lamp)?);
    assert!(world.set_block(&view, WIRE, BlockState::new("minecraft:redstone_wire"))?);

    let veto = Arc::new(AtomicBool::new(true));
    let seen = Arc::new(Mutex::new(Vec::new()));
    world.install_block_physics(Some(Arc::new({
        let veto = veto.clone();
        let seen = seen.clone();
        move |event| {
            if event.pos == LAMP {
                seen.lock().unwrap().push((event.source, event.state));
                return !veto.load(Ordering::Relaxed);
            }
            true
        }
    })));
    let power = BlockState::new("minecraft:redstone_block");
    assert!(world.set_block(&view, SOURCE, power.clone())?);
    assert_eq!(property(&view, WIRE, "power"), "15");
    assert_eq!(property(&view, LAMP, "lit"), "false");
    assert!(seen.lock().unwrap().contains(&(WIRE, state)));

    assert!(world.set_block(&view, SOURCE, BlockState::new("minecraft:air"))?);
    veto.store(false, Ordering::Relaxed);
    assert!(world.set_block(&view, SOURCE, power)?);
    assert_eq!(property(&view, LAMP, "lit"), "true");
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_live_disable_signals_drains_powered_wire() {
    const SOURCE: Pos = [62, 64, 40];
    const WIRES: [Pos; 2] = [[63, 64, 40], [64, 64, 40]];
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    set_alternate_current(&world, UpdateOrder::HorizontalFirstOutward);
    let view = manual_view(&world);
    world
        .set_block(&view, SOURCE, BlockState::new("minecraft:redstone_block"))
        .unwrap();
    for pos in WIRES {
        world
            .set_block(&view, pos, BlockState::new("minecraft:redstone_wire"))
            .unwrap();
    }
    assert_eq!(property(&view, WIRES[0], "power"), "15");
    assert_eq!(property(&view, WIRES[1], "power"), "14");
    world.reload.publish(PlaySettings {
        disable_signals: true,
        ..Default::default()
    });
    let circuits = world.circuit.clone();
    let ground = world.ground.clone();
    world
        .call(CENTER, move |chunks| {
            circuits
                .get()
                .unwrap()
                .apply(
                    chunks,
                    ground.get().unwrap(),
                    &[Action::Recheck(WIRES[0])],
                    None,
                )
                .unwrap();
        })
        .unwrap();
    for pos in WIRES {
        assert_eq!(property(&view, pos, "power"), "0");
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_live_reads_directional_strong_power_through_conductor() {
    const LEVER: Pos = [63, 65, 40];
    const RELAY: Pos = [63, 64, 40];
    const WIRE: Pos = [64, 64, 40];
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    set_alternate_current(&world, UpdateOrder::HorizontalFirstOutward);
    let view = manual_view(&world);
    for (pos, state) in [
        (RELAY, BlockState::new("minecraft:stone")),
        (LEVER, floor("minecraft:lever")),
        (
            WIRE,
            BlockState::new("minecraft:redstone_wire")
                .with_property("east", "none")
                .with_property("north", "none")
                .with_property("power", "0")
                .with_property("south", "none")
                .with_property("west", "none"),
        ),
    ] {
        assert!(world.set_block(&view, pos, state).unwrap());
    }
    assert_eq!(property(&view, WIRE, "power"), "0");
    interact(&world, &view, LEVER);
    assert_eq!(property(&view, WIRE, "power"), "15");
    interact(&world, &view, LEVER);
    assert_eq!(property(&view, WIRE, "power"), "0");
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_live_update_order_changes_lamp_event_order() {
    const WIRE: Pos = [63, 64, 40];
    const SOURCE: Pos = [62, 64, 40];
    const EAST: Pos = [64, 64, 40];
    const BELOW: Pos = [63, 63, 40];
    let dir = tempfile::tempdir().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let listener = log.clone();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |event| {
            if [EAST, BELOW].contains(&event.pos) && event.new_current == 15 {
                listener.lock().unwrap().push(event.pos);
            }
            event.new_current
        })),
    );
    let view = manual_view(&world);
    for pos in [EAST, BELOW] {
        world
            .set_block(&view, pos, BlockState::new("minecraft:redstone_lamp"))
            .unwrap();
    }
    world
        .set_block(&view, WIRE, BlockState::new("minecraft:redstone_wire"))
        .unwrap();
    for (order, expected) in [
        (UpdateOrder::HorizontalFirstOutward, [EAST, BELOW]),
        (UpdateOrder::VerticalFirstOutward, [BELOW, EAST]),
        (UpdateOrder::HorizontalFirstInward, [EAST, BELOW]),
        (UpdateOrder::VerticalFirstInward, [BELOW, EAST]),
        (UpdateOrder::HorizontalFirstOutward, [EAST, BELOW]),
    ] {
        set_alternate_current(&world, order);
        world
            .set_block(&view, SOURCE, BlockState::new("minecraft:redstone_block"))
            .unwrap();
        assert_eq!(std::mem::take(&mut *log.lock().unwrap()), expected);
        world
            .set_block(&view, SOURCE, BlockState::new("minecraft:air"))
            .unwrap();
        // The support lamp is in the chunk west of EDGE.
        let circuits = world.circuit.clone();
        let ground = world.ground.clone();
        world
            .call(CENTER, move |chunks| {
                for _ in 0..4 {
                    circuits
                        .get()
                        .unwrap()
                        .run_active(
                            chunks,
                            ground.get().unwrap(),
                            vec![chunk(BELOW), EDGE],
                            Vec::new(),
                        )
                        .unwrap();
                }
            })
            .unwrap();
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn alternate_current_live_breaks_unsupported_wire_once_and_clamps_events() {
    const SOURCE: Pos = [62, 64, 40];
    const WIRE: Pos = [63, 64, 40];
    const SUPPORT: Pos = [63, 63, 40];
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(|event| {
            if event.pos == WIRE && event.new_current == 15 {
                99
            } else {
                event.new_current
            }
        })),
    );
    set_alternate_current(&world, UpdateOrder::HorizontalFirstOutward);
    let view = manual_view(&world);
    world
        .set_block(&view, SOURCE, BlockState::new("minecraft:redstone_block"))
        .unwrap();
    world
        .set_block(&view, WIRE, BlockState::new("minecraft:redstone_wire"))
        .unwrap();
    assert_eq!(property(&view, WIRE, "power"), "15");
    let air = BlockState::new("minecraft:air");
    assert!(world.set_block(&view, SUPPORT, air.clone()).unwrap());
    assert_eq!(view.block(WIRE), Some(air));
    let dust = Item::new("redstone", 1).unwrap();
    let drops = world.drops(CENTER, 0).items;
    assert_eq!(drops.len(), 1);
    assert_eq!(drops.values().next().unwrap().item(), Some(&dust));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn button_and_lamp_delays_survive_suspension_replacement_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let mut fields = Compound::new();
    fields.insert("i", Tag::String("minecraft:observer".into()));
    fields.insert("t", Tag::Int(8));
    fields.insert("unknown", Tag::Long(42));
    let other = Tag::Compound(fields);
    let copy = other.clone();
    world
        .call(CENTER, move |chunks| {
            let mut snapshot = chunks[&EDGE].chunk.write().unwrap();
            Arc::make_mut(&mut snapshot).set_block_ticks(vec![copy]);
        })
        .unwrap();
    world
        .set_block(&view, BUTTON, floor("minecraft:oak_button"))
        .unwrap();
    world
        .set_block(&view, LAMP, BlockState::new("minecraft:redstone_lamp"))
        .unwrap();
    interact(&world, &view, BUTTON);
    assert_eq!(delay(&view, BUTTON), Some(30));
    assert_eq!(property(&view, LAMP, "lit"), "true");
    advance(&world, 17);
    interact(&world, &view, BUTTON);
    assert_eq!(delay(&view, BUTTON), Some(13));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    assert_eq!(delay(&view, BUTTON), Some(13));
    advance(&world, 12);
    assert_eq!(property(&view, BUTTON, "powered"), "true");
    advance(&world, 1);
    assert_eq!(property(&view, BUTTON, "powered"), "false");
    assert_eq!(delay(&view, LAMP), Some(4));
    advance(&world, 3);
    assert_eq!(property(&view, LAMP, "lit"), "true");
    interact(&world, &view, BUTTON);
    advance(&world, 1);
    assert_eq!(delay(&view, LAMP), None);
    assert_eq!(property(&view, LAMP, "lit"), "true");
    world
        .set_block(&view, BUTTON, BlockState::new("minecraft:stone"))
        .unwrap();
    advance(&world, 4);
    assert_eq!(property(&view, LAMP, "lit"), "false");
    advance(&world, 25);
    assert_eq!(view.block(BUTTON), Some(BlockState::new("minecraft:stone")));
    assert_eq!(view.chunk(EDGE).unwrap().block_ticks().unwrap(), &[other]);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn edge_updates_wait_for_writes_and_support_loss_removes_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let (view, _) = world.watch(CENTER).unwrap();
    let lever = [46, 64, 40];
    let dust = [47, 64, 40];
    let bulb = [48, 64, 40];
    world
        .set_block(&view, lever, floor("minecraft:lever"))
        .unwrap();
    world
        .set_block(&view, dust, BlockState::new("minecraft:redstone_wire"))
        .unwrap();
    world
        .set_block(
            &view,
            bulb,
            BlockState::new("minecraft:waxed_oxidized_copper_bulb"),
        )
        .unwrap();
    let token = world
        .call(CENTER, move |chunks| {
            chunks.get_mut(&chunk(bulb)).unwrap().begin_write()
        })
        .unwrap();
    let previous = view.block(lever).unwrap();
    interact(&world, &view, lever);
    assert_eq!(
        world.use_switch(&view, lever, &previous, 1, 0.).unwrap(),
        SwitchUse::Stale
    );
    assert_eq!(property(&view, dust, "power"), "0");
    drop(token);
    world.call(CENTER, |_| ()).unwrap();
    assert_eq!(property(&view, dust, "power"), "15");
    assert_eq!(property(&view, bulb, "powered"), "true");
    assert_eq!(property(&view, bulb, "lit"), "true");
    world
        .set_block(&view, [47, 63, 40], BlockState::new("minecraft:air"))
        .unwrap();
    assert_eq!(view.block(dust), Some(BlockState::new("minecraft:air")));
    assert_eq!(property(&view, bulb, "powered"), "false");
    assert_eq!(property(&view, bulb, "lit"), "true");
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn disabled_signals_allow_controls_and_dust_shape_without_powering_receivers() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), true);
    let (view, _) = world.watch(CENTER).unwrap();
    let dust = [40, 64, 42];
    world
        .set_block(&view, dust, BlockState::new("minecraft:redstone_wire"))
        .unwrap();
    interact(&world, &view, dust);
    assert_eq!(property(&view, dust, "north"), "side");
    interact(&world, &view, dust);
    assert_eq!(
        view.block(dust)
            .unwrap()
            .property("north")
            .unwrap()
            .to_string_lossy(),
        "none"
    );
    world
        .set_block(&view, BUTTON, floor("minecraft:polished_blackstone_button"))
        .unwrap();
    let lamp = BlockState::new("minecraft:redstone_lamp").with_property("lit", "false");
    world.set_block(&view, LAMP, lamp.clone()).unwrap();
    pause(&world);
    interact(&world, &view, BUTTON);
    assert_eq!(property(&view, BUTTON, "powered"), "true");
    assert_eq!(delay(&view, BUTTON), Some(20));
    assert_eq!(view.block(LAMP), Some(lamp));
    let (_active, _) = world.watch(EDGE).unwrap();
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Play)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while delay(&view, BUTTON).is_some() {
        assert!(Instant::now() < deadline);
        world.call(EDGE, |_| ()).unwrap();
    }
    assert_eq!(property(&view, BUTTON, "powered"), "false");
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn unavailable_inputs_are_not_falling_edges_and_seams_reconcile_after_load() {
    let dir = tempfile::tempdir().unwrap();
    let bulb = [79, 64, 40];
    let lamp = [79, 64, 41];
    let (world, executor) = start(dir.path(), false);
    let (view, _) = world.watch(EDGE).unwrap();
    world
        .set_block(&view, bulb, BlockState::new("minecraft:copper_bulb"))
        .unwrap();
    world
        .set_block(&view, lamp, BlockState::new("minecraft:redstone_lamp"))
        .unwrap();
    for z in 40..=41 {
        world
            .set_block(
                &view,
                [80, 64, z],
                BlockState::new("minecraft:redstone_block"),
            )
            .unwrap();
    }
    assert_eq!(property(&view, bulb, "powered"), "true");
    assert_eq!(property(&view, lamp, "lit"), "true");
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let (view, _) = world.watch(CENTER).unwrap();
    assert!(view.block([80, 64, 40]).is_none());
    world
        .set_block(&view, [78, 64, 40], BlockState::new("minecraft:stone"))
        .unwrap();
    assert_eq!(property(&view, bulb, "powered"), "true");
    assert_eq!(property(&view, lamp, "lit"), "true");
    assert_eq!(delay(&view, lamp), None);
    // A different viewer can change both sources while their receivers
    // are outside its ticket. Rejoining the two halves must see that edge.
    drop(view);
    let east = ChunkPos::new(7, 2);
    let (side, _) = world.watch(east).unwrap();
    world
        .call(east, |chunks| assert!(!chunks.contains_key(&EDGE)))
        .unwrap();
    for z in 40..=41 {
        world
            .set_block(&side, [80, 64, z], BlockState::new("minecraft:air"))
            .unwrap();
    }
    let (view, _) = world.watch(CENTER).unwrap();
    world.call(CENTER, |_| ()).unwrap();
    assert_eq!(property(&view, bulb, "powered"), "false");
    assert_eq!(property(&view, bulb, "lit"), "true");
    assert_eq!(delay(&view, lamp), Some(4));
    advance(&world, 4);
    assert_eq!(property(&view, lamp, "lit"), "false");
    executor.shutdown().unwrap();
}

const TORCH: Pos = [65, 65, 40];
const SHADE: Pos = [66, 65, 40];

fn inverter(world: &World, view: &View) {
    let state = BlockState::new("minecraft:lever")
        .with_property("facing", "west")
        .with_property("face", "wall")
        .with_property("powered", "false");
    for (pos, block) in [
        (LAMP, BlockState::new("minecraft:stone")),
        (BUTTON, state),
        (
            TORCH,
            BlockState::new("minecraft:redstone_torch").with_property("lit", "true"),
        ),
        (
            SHADE,
            BlockState::new("minecraft:redstone_lamp").with_property("lit", "true"),
        ),
    ] {
        assert!(world.set_block(view, pos, block).unwrap());
    }
}

#[test]
#[ignore = "uses the assembled block registry"]
fn torch_burnout_preserves_the_full_restart_delay_in_anvil() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    inverter(&world, &view);
    for cycle in 1..=8 {
        interact(&world, &view, BUTTON);
        assert_eq!(delay(&view, TORCH), Some(2));
        advance(&world, 1);
        assert_eq!(property(&view, TORCH, "lit"), "true");
        advance(&world, 1);
        assert_eq!(property(&view, TORCH, "lit"), "false");
        assert_eq!(delay(&view, SHADE), Some(4));
        interact(&world, &view, BUTTON);
        if cycle < 8 {
            assert_eq!(delay(&view, TORCH), Some(2));
            advance(&world, 2);
            assert_eq!(property(&view, TORCH, "lit"), "true");
            assert_eq!(property(&view, SHADE, "lit"), "true");
        }
    }
    assert_eq!(delay(&view, TORCH), Some(160));
    advance(&world, 4);
    assert_eq!(property(&view, SHADE, "lit"), "false");
    assert_eq!(delay(&view, TORCH), Some(156));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    advance(&world, 155);
    assert_eq!(delay(&view, TORCH), Some(1));
    assert_eq!(property(&view, TORCH, "lit"), "false");
    advance(&world, 1);
    assert_eq!(delay(&view, TORCH), None);
    assert_eq!(property(&view, TORCH, "lit"), "true");
    assert_eq!(property(&view, SHADE, "lit"), "true");
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn vetoed_torch_tick_does_not_consume_a_burnout_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let listener = log.clone();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |event| {
            if event.pos != TORCH {
                return event.new_current;
            }
            assert!(event.owner.owns(EDGE));
            let [x, y, z] = TORCH;
            let before = event
                .chunk
                .block(x, y, z)
                .unwrap()
                .property("lit")
                .unwrap()
                .to_string_lossy();
            let mut trace = listener.lock().unwrap();
            trace.push((before.to_string(), event.old_current, event.new_current));
            if trace.len() == 1 {
                7
            } else {
                event.new_current
            }
        })),
    );
    let view = manual_view(&world);
    inverter(&world, &view);
    for i in 0..8 {
        interact(&world, &view, BUTTON);
        advance(&world, 2);
        assert_eq!(
            property(&view, TORCH, "lit"),
            if i == 0 { "true" } else { "false" }
        );
        assert_eq!(delay(&view, TORCH), None);
        interact(&world, &view, BUTTON);
        advance(&world, 2);
        assert_eq!(property(&view, TORCH, "lit"), "true");
    }
    let trace = log.lock().unwrap();
    assert_eq!(trace.len(), 15);
    assert_eq!(trace[0], ("true".into(), 15, 0));
    assert_eq!(trace[1], ("true".into(), 15, 0));
    assert_eq!(trace[2], ("false".into(), 0, 15));
    drop(trace);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn reopening_a_vetoed_lamp_does_not_create_a_neighbor_event() {
    let dir = tempfile::tempdir().unwrap();
    let vetoed = Arc::new(Mutex::new(Vec::new()));
    let events = vetoed.clone();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |e| {
            if e.pos == LAMP && e.new_current == 0 {
                events.lock().unwrap().push(e.pos);
                return e.old_current;
            }
            e.new_current
        })),
    );
    let view = manual_view(&world);
    world
        .set_block(&view, BUTTON, floor("minecraft:lever"))
        .unwrap();
    world
        .set_block(&view, LAMP, BlockState::new("minecraft:redstone_lamp"))
        .unwrap();
    interact(&world, &view, BUTTON);
    interact(&world, &view, BUTTON);
    advance(&world, 4);
    assert_eq!(*vetoed.lock().unwrap(), [LAMP]);
    assert_eq!(property(&view, LAMP, "lit"), "true");
    assert_eq!(delay(&view, LAMP), None);
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    world.call(CENTER, |_| ()).unwrap();
    assert_eq!(delay(&view, LAMP), None);
    advance(&world, 5);
    assert_eq!(property(&view, LAMP, "lit"), "true");
    world
        .set_block(&view, [66, 64, 40], BlockState::new("minecraft:stone"))
        .unwrap();
    assert_eq!(delay(&view, LAMP), Some(4));
    advance(&world, 4);
    assert_eq!(property(&view, LAMP, "lit"), "false");
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn repeater_priorities_short_pulse_restart_and_side_lock() {
    use crate::redstone::placement;
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let lever = [65, 64, 40];
    let diode = [66, 64, 40];
    let lamp = [67, 64, 40];
    let side = [66, 64, 41];
    let input = [66, 64, 42];
    let queue = |view: &View| {
        view.chunk(EDGE)
            .unwrap()
            .block_ticks()
            .unwrap()
            .iter()
            .filter_map(|t| ticks::Tick::read(EDGE, t))
            .find(|t| t.pos == diode)
            .map(|t| (t.delay, t.priority))
    };
    world
        .set_block(&view, lever, floor("minecraft:lever"))
        .unwrap();
    world
        .set_block(&view, diode, placement::repeater(-90.))
        .unwrap();
    world
        .set_block(&view, lamp, BlockState::new("minecraft:redstone_lamp"))
        .unwrap();
    interact(&world, &view, diode);
    interact(&world, &view, diode);
    assert_eq!(property(&view, diode, "delay"), "3");
    interact(&world, &view, lever);
    assert_eq!(queue(&view), Some((6, -1)));
    advance(&world, 2);
    interact(&world, &view, lever);
    assert_eq!(queue(&view), Some((4, -1)));
    advance(&world, 4);
    assert_eq!(property(&view, diode, "powered"), "true");
    assert_eq!(property(&view, lamp, "lit"), "true");
    assert_eq!(queue(&view), Some((6, -2)));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    assert_eq!(queue(&view), Some((6, -2)));
    world
        .set_block(&view, side, placement::repeater(180.))
        .unwrap();
    world
        .set_block(&view, input, floor("minecraft:lever"))
        .unwrap();
    interact(&world, &view, input);
    advance(&world, 2);
    assert_eq!(property(&view, diode, "locked"), "true");
    advance(&world, 6);
    assert_eq!(queue(&view), None);
    assert_eq!(property(&view, diode, "powered"), "true");
    interact(&world, &view, input);
    advance(&world, 2);
    assert_eq!(property(&view, diode, "locked"), "false");
    assert_eq!(queue(&view), Some((6, -2)));
    advance(&world, 6);
    assert_eq!(property(&view, diode, "powered"), "false");
    assert_eq!(delay(&view, lamp), Some(4));
    advance(&world, 4);
    assert_eq!(property(&view, lamp, "lit"), "false");
    world
        .set_block(&view, [66, 63, 40], BlockState::new("minecraft:air"))
        .unwrap();
    assert_eq!(view.block(diode), Some(BlockState::new("minecraft:air")));
    executor.shutdown().unwrap();
}

fn output(view: &View, pos: Pos) -> u8 {
    view.chunk(chunk(pos))
        .unwrap()
        .comparator_output(pos)
        .unwrap()
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_reads_anchor_charge_and_last_shelf_slot_directly_and_through_stone() {
    use crate::chunk::Shelf;
    use crate::redstone::placement;
    const SOURCE: Pos = [66, 64, 40];
    const DIRECT: Pos = [66, 64, 41];
    const THROUGH: Pos = [68, 64, 40];
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    for (pos, state) in [
        ([67, 64, 40], BlockState::new("minecraft:stone")),
        (DIRECT, placement::comparator(0.)),
        (THROUGH, placement::comparator(-90.)),
    ] {
        assert!(world.set_block(&view, pos, state).unwrap());
    }
    let check = |expected| {
        for reader in [DIRECT, THROUGH] {
            assert_eq!(delay(&view, reader), Some(2));
        }
        advance(&world, 2);
        for reader in [DIRECT, THROUGH] {
            assert_eq!(output(&view, reader), expected);
        }
    };
    for (charge, expected) in [(1, 3), (2, 7), (3, 11), (4, 15), (0, 0)] {
        let anchor = BlockState::new("minecraft:respawn_anchor")
            .with_property("charges", charge.to_string());
        assert!(world.set_block(&view, SOURCE, anchor).unwrap());
        check(expected);
    }
    let mut shelf = Shelf::default();
    for (slot, insert, expected) in [(5, true, 6), (1, true, 2), (5, false, 6), (1, false, 2)] {
        shelf.slots[slot] = insert.then(|| Item::new("book", 1).unwrap());
        shelf.last = slot as i32;
        let updated = shelf.clone();
        let registry = world.registry.clone().unwrap();
        world
            .commit(CENTER, move |chunks| {
                let loaded = chunks.get_mut(&EDGE).unwrap();
                let [x, y, z] = SOURCE;
                {
                    let mut snapshot = loaded.chunk.write().unwrap();
                    let data = Arc::make_mut(&mut snapshot);
                    data.set_block(x, y, z, updated.state("north")).unwrap();
                    data.set_shelf(x, y, z, &updated, &registry).unwrap();
                }
                loaded.container_shape_changed(SOURCE);
                loaded.container_changed(SOURCE);
            })
            .unwrap();
        check(expected);
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn lectern_pages_notify_comparators_and_keep_the_first_pulse_deadline() {
    use crate::books::{Text, Writable};
    use crate::chunk::{LECTERN, Lectern};
    const AT: Pos = [65, 64, 40];
    const READER: Pos = [66, 64, 40];
    const BELOW: Pos = [65, 63, 41];
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |e| {
            if e.pos != AT {
                return e.new_current;
            }
            let mut rows = log.lock().unwrap();
            rows.push((e.old_current, e.new_current));
            // callBinaryRedstoneChange requires exactly 15 or 0.
            if matches!(rows.len(), 1 | 3) {
                7
            } else {
                e.new_current
            }
        })),
    );
    let view = manual_view(&world);
    for (pos, state) in [
        ([65, 63, 40], BlockState::new("minecraft:stone")),
        (
            BELOW,
            BlockState::new("minecraft:redstone_lamp").with_property("lit", "false"),
        ),
        (READER, crate::redstone::placement::comparator(-90.)),
    ] {
        assert!(world.set_block(&view, pos, state).unwrap());
    }
    let registry = world.registry.clone().unwrap();
    world
        .call(CENTER, move |chunks| {
            let [x, y, z] = AT;
            let mut snapshot = chunks[&EDGE].chunk.write().unwrap();
            let data = Arc::make_mut(&mut snapshot);
            let state = BlockState::new(LECTERN)
                .with_property("facing", "north")
                .with_property("has_book", "true")
                .with_property("powered", "false");
            data.set_block(x, y, z, state).unwrap();
            let mut book = Item::new("writable_book", 1).unwrap();
            book.set_writable_book(&Writable {
                pages: vec![Text::default(); 3],
            })
            .unwrap();
            data.set_lectern(
                x,
                y,
                z,
                &Lectern {
                    book: Some(book),
                    page: 0,
                },
                &registry,
            )
            .unwrap();
        })
        .unwrap();
    let turn = |page| {
        let circuit = world.circuit.clone();
        let ground = world.ground.clone();
        world
            .call(CENTER, move |chunks| {
                let sim = circuit.get().unwrap();
                let [x, y, z] = AT;
                {
                    let mut snapshot = chunks[&EDGE].chunk.write().unwrap();
                    let data = Arc::make_mut(&mut snapshot);
                    let mut stand = data.lectern(x, y, z, &sim.registry).unwrap();
                    assert!(stand.set_page(page));
                    data.set_lectern(x, y, z, &stand, &sim.registry).unwrap();
                }
                sim.lectern_page_changed(chunks, ground.get().unwrap(), AT)
                    .unwrap();
            })
            .unwrap();
    };
    turn(1);
    assert_eq!(property(&view, AT, "powered"), "false");
    assert_eq!(delay(&view, AT), Some(2));
    advance(&world, 2);
    assert_eq!(output(&view, READER), 8);
    turn(2);
    assert_eq!(property(&view, AT, "powered"), "true");
    // The lamp is diagonally below the lectern, beside the support.
    assert_eq!(property(&view, BELOW, "lit"), "true");
    advance(&world, 1);
    turn(0);
    assert_eq!(delay(&view, AT), Some(1));
    advance(&world, 1);
    assert_eq!(output(&view, READER), 1);
    assert_eq!(property(&view, AT, "powered"), "true");
    assert_eq!(delay(&view, AT), None);
    turn(2);
    advance(&world, 2);
    assert_eq!(output(&view, READER), 15);
    assert_eq!(property(&view, AT, "powered"), "false");
    assert_eq!(
        *events.lock().unwrap(),
        [(0, 15), (0, 15), (15, 0), (15, 0)]
    );
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_first_read_unpacks_treasure_only_after_commit() {
    use crate::chunk::ChestPair;
    use crate::redstone::placement;
    use crate::terrain::structure::GeneratedChest;

    let dir = tempfile::tempdir().unwrap();
    let chest @ [x, y, z] = [63, 64, 40];
    let lid = [x, y + 1, z];
    let device = [64, 64, 40];
    let seed = 424242;
    {
        let save = Save::open(dir.path()).unwrap();
        let mut data = crate::storage::flat_chunk(chunk(chest));
        let single = ChestPair::placement(chest, 0., [0, 1, 0], false, false, |_| None);
        data.set_block(x, y, z, single).unwrap();
        let deferred = GeneratedChest {
            pos: chest,
            loot_table: "minecraft:chests/buried_treasure",
            loot_seed: seed,
        };
        let mut fields = data.into_nbt();
        fields.insert(
            "block_entities",
            Tag::List(vec![Tag::Compound(deferred.to_nbt())]),
        );
        save.write(&ChunkData::from_nbt(fields).unwrap()).unwrap();
    }
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let grid = StorageGrid::SINGLE_CHEST;
    let sealed = || {
        grid.chest_roll(&view.chunk(chunk(chest)).unwrap(), chest)
            .unwrap()
            .map(|r| r.seed)
    };
    let circuits = world.circuit.clone();
    world
        .call(CENTER, move |chunks| {
            let power = circuits.get().unwrap();
            let state = placement::comparator(-90.);
            assert_eq!(power.placement(chunks, device, state.clone()), Some(state));
            assert_eq!(power.analog(chunks, chest, None), None);
        })
        .unwrap();
    assert_eq!(sealed(), Some(seed));

    // Exercise the same post-publication hook as a committed item placement.
    let read = |release: Option<Arc<()>>| {
        let circuits = world.circuit.clone();
        world
            .commit(CENTER, move |chunks| {
                drop(release);
                circuits.get().unwrap().placed_diode(chunks, device)
            })
            .unwrap()
            .unwrap();
    };
    assert!(
        world
            .set_block(&view, lid, BlockState::new("minecraft:stone"))
            .unwrap()
    );
    assert!(
        world
            .set_block(&view, device, placement::comparator(-90.))
            .unwrap()
    );
    read(None);
    assert_eq!(sealed(), Some(seed));
    assert_eq!(delay(&view, device), None);

    assert!(
        world
            .set_block(&view, lid, BlockState::new("minecraft:air"))
            .unwrap()
    );
    // A staged write on the chest's side of the seam must not lose a roll.
    let token = world
        .call(CENTER, move |chunks| {
            chunks.get_mut(&chunk(chest)).unwrap().begin_write()
        })
        .unwrap();
    read(None);
    assert_eq!(sealed(), Some(seed));
    assert_eq!(delay(&view, device), None);
    read(Some(token));
    assert_eq!(sealed(), None);
    let registry = world.registry.clone().unwrap();
    let expected = crate::loot::treasure::buried(seed).unwrap();
    let unpacked = view.chunk(chunk(chest)).unwrap();
    assert_eq!(grid.read(&unpacked, chest, &registry).unwrap(), expected);
    let signal = comparator::fullness(&registry, &expected).unwrap();
    assert!(signal > 0);
    assert_eq!(delay(&view, device), Some(2));
    advance(&world, 1);
    assert_eq!(output(&view, device), 0);
    advance(&world, 1);
    assert_eq!(output(&view, device), signal);
    assert!(Arc::ptr_eq(&unpacked, &view.chunk(chunk(chest)).unwrap()));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let (view, _) = world.watch(CENTER).unwrap();
    let saved = view.chunk(chunk(chest)).unwrap();
    assert_eq!(grid.chest_roll(&saved, chest).unwrap(), None);
    assert_eq!(grid.read(&saved, chest, &registry).unwrap(), expected);
    assert_eq!(output(&view, device), signal);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_analog_chain_survives_restart_and_support_loss() {
    use crate::redstone::placement;
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let input = [65, 64, 40];
    let first = [66, 64, 40];
    let second = [67, 64, 40];
    let dust = [68, 64, 40];
    for (at, state) in [
        (first, placement::comparator(-90.)),
        (second, placement::comparator(-90.)),
        (dust, BlockState::new("minecraft:redstone_wire")),
        ([66, 64, 41], BlockState::new("minecraft:redstone_wire")),
        ([66, 64, 42], BlockState::new("minecraft:redstone_wire")),
        ([66, 64, 43], BlockState::new("minecraft:redstone_block")),
        (input, BlockState::new("minecraft:redstone_block")),
    ] {
        assert!(world.set_block(&view, at, state).unwrap());
    }
    assert_eq!(property(&view, [66, 64, 41], "power"), "14");
    let queued = view.chunk(EDGE).unwrap();
    let tick = queued
        .block_ticks()
        .unwrap()
        .iter()
        .filter_map(|entry| ticks::Tick::read(EDGE, entry))
        .find(|tick| tick.pos == first)
        .unwrap();
    assert_eq!((tick.delay, tick.priority), (2, -1));
    assert_eq!(output(&view, first), 0);
    advance(&world, 2);
    assert_eq!(output(&view, first), 15);
    assert_eq!(delay(&view, second), Some(2));
    advance(&world, 2);
    assert_eq!(property(&view, dust, "power"), "15");
    interact(&world, &view, first);
    assert_eq!(property(&view, first, "mode"), "subtract");
    assert_eq!(property(&view, first, "powered"), "true");
    assert_eq!(output(&view, first), 1);
    assert_eq!(delay(&view, second), Some(2));
    advance(&world, 1);
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    assert_eq!(output(&view, first), 1);
    assert_eq!(output(&view, second), 15);
    assert_eq!(delay(&view, second), Some(1));
    advance(&world, 1);
    assert_eq!(output(&view, second), 1);
    assert_eq!(property(&view, dust, "power"), "1");
    assert!(
        world
            .set_block(&view, [66, 63, 40], BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert_eq!(view.block(first), Some(BlockState::new("minecraft:air")));
    assert_eq!(view.chunk(EDGE).unwrap().block_entities().unwrap().len(), 1);
    advance(&world, 2);
    assert_eq!(property(&view, second, "powered"), "false");
    assert_eq!(output(&view, second), 0);
    assert_eq!(property(&view, dust, "power"), "0");
    assert!(
        world
            .set_block(&view, second, BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert!(
        view.chunk(EDGE)
            .unwrap()
            .block_entities()
            .unwrap()
            .is_empty()
    );
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_veto_keeps_output_and_mode_then_locks_a_side_repeater() {
    use crate::redstone::placement;
    let dir = tempfile::tempdir().unwrap();
    let device = [66, 64, 40];
    let repeater = [67, 64, 40];
    let input = [65, 64, 40];
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let (world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |e| {
            if e.pos != device {
                return e.new_current;
            }
            let mut rows = log.lock().unwrap();
            rows.push((
                e.chunk
                    .block(66, 64, 40)
                    .unwrap()
                    .property("mode")
                    .unwrap()
                    .to_string_lossy(),
                e.chunk.comparator_output(device).unwrap(),
                e.old_current,
                e.new_current,
            ));
            if rows.len() == 1 { 7 } else { e.new_current }
        })),
    );
    let view = manual_view(&world);
    for (at, state) in [
        (device, placement::comparator(-90.)),
        (repeater, placement::repeater(0.)),
        (
            input,
            BlockState::new("minecraft:composter").with_property("level", "6"),
        ),
    ] {
        assert!(world.set_block(&view, at, state).unwrap());
    }
    interact(&world, &view, device);
    assert_eq!(property(&view, device, "mode"), "subtract");
    assert_eq!(property(&view, device, "powered"), "false");
    assert_eq!(output(&view, device), 6);
    assert_eq!(property(&view, repeater, "locked"), "false");
    // In subtract mode, an unchanged output skips the binary retry.
    advance(&world, 2);
    assert_eq!(events.lock().unwrap().len(), 1);
    interact(&world, &view, device);
    assert_eq!(property(&view, device, "powered"), "true");
    assert_eq!(property(&view, repeater, "locked"), "true");
    assert!(
        world
            .set_block(&view, input, BlockState::new("minecraft:air"))
            .unwrap()
    );
    advance(&world, 2);
    assert_eq!(property(&view, repeater, "locked"), "false");
    assert_eq!(
        *events.lock().unwrap(),
        [
            ("subtract".into(), 6, 0, 15),
            ("compare".into(), 6, 0, 15),
            ("compare".into(), 0, 15, 0),
        ]
    );
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_reads_changed_inventory_through_stone_and_across_a_chest_pair() {
    use crate::chunk::ChestPair;
    use crate::redstone::placement;
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let device = [66, 64, 40];
    let chest = [64, 64, 40];
    let other = [63, 64, 40];
    let single = ChestPair::placement(chest, 0., [0, 1, 0], false, false, |p| view.block(p));
    for (at, state) in [
        (device, placement::comparator(-90.)),
        ([65, 64, 40], BlockState::new("minecraft:stone")),
        (chest, single),
    ] {
        assert!(world.set_block(&view, at, state).unwrap());
    }
    let check = |expected| {
        world.call(CENTER, |_| ()).unwrap();
        assert_eq!(delay(&view, device), Some(2));
        advance(&world, 2);
        assert_eq!(output(&view, device), expected);
    };
    let write = |items| {
        world
            .write_container(&view, chest, view.chunk(EDGE).unwrap(), items, false)
            .unwrap()
            .unwrap();
    };
    let mut slots = vec![None; 27];
    slots[0] = Some(Item::new("stone", 1).unwrap());
    write(slots);
    check(1);
    write(vec![Some(Item::new("stone", 64).unwrap()); 27]);
    check(15);
    let side = ChestPair::placement(other, 0., [0, 1, 0], false, false, |p| view.block(p));
    let pair = ChestPair::from_half(other, &side).unwrap();
    assert!(world.set_block(&view, other, side).unwrap());
    check(8);
    let both = world.double_chest(&view, pair).unwrap().unwrap();
    let mut items = both.slots(world.registry.as_ref().unwrap()).unwrap();
    for item in &mut items[27..] {
        *item = Some(Item::new("iron_pickaxe", 1).unwrap());
    }
    world
        .write_double_chest(&view, &both, items)
        .unwrap()
        .unwrap();
    check(15);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "uses the assembled block registry"]
fn comparator_inventory_commit_survives_last_view_disconnect_before_the_next_tick() {
    use crate::chunk::ChestPair;
    use crate::redstone::placement;
    for paired in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = start(dir.path(), false);
        let (view, _) = world.watch(CENTER).unwrap();
        // The seam runs between the chest and the comparator in the
        // single case, and between the two chest halves in the paired case.
        let chest = [if paired { 64 } else { 63 }, 64, 40];
        let device = [chest[0] + 1, 64, 40];
        let single = ChestPair::placement(chest, 0., [0, 1, 0], false, false, |p| view.block(p));
        assert!(world.set_block(&view, chest, single).unwrap());
        let pair = paired.then(|| {
            let other = [63, 64, 40];
            let half = ChestPair::placement(other, 0., [0, 1, 0], false, false, |p| view.block(p));
            let pair = ChestPair::from_half(other, &half).unwrap();
            assert_eq!(pair.positions(), [chest, other]);
            assert!(world.set_block(&view, other, half).unwrap());
            pair
        });
        assert!(
            world
                .set_block(&view, device, placement::comparator(-90.))
                .unwrap()
        );
        // Owner requests still run while paused. No later simulation pass
        // can hide a missing notification from the inventory commit.
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        world.call(CENTER, |_| ()).unwrap();
        assert_eq!(delay(&view, device), None);
        let full = vec![Some(Item::new("stone", 64).unwrap()); 27];
        if let Some(pair) = pair {
            let current = world.double_chest(&view, pair).unwrap().unwrap();
            let mut items = vec![None; 27];
            items.extend(full);
            world
                .write_double_chest(&view, &current, items)
                .unwrap()
                .unwrap();
        } else {
            world
                .write_container(&view, chest, view.chunk(chunk(chest)).unwrap(), full, false)
                .unwrap()
                .unwrap();
        }
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks().unwrap();
        drop(world);

        let (world, executor) = start(dir.path(), false);
        let view = manual_view(&world);
        assert_eq!(delay(&view, device), Some(2), "paired={paired}");
        advance(&world, 1);
        assert_eq!(output(&view, device), 0);
        advance(&world, 1);
        assert_eq!(output(&view, device), if paired { 8 } else { 15 });
        assert_eq!(delay(&view, device), None);
        executor.shutdown().unwrap();
    }
}

#[test]
#[ignore = "uses the assembled block registry"]
fn hopper_locks_across_a_seam_and_keeps_comparator_contents() -> io::Result<()> {
    use crate::chunk::HOPPER;
    use crate::redstone::placement;
    for disabled in [false, true] {
        let dir = tempfile::tempdir()?;
        let (world, executor) = start(dir.path(), disabled);
        let view = manual_view(&world);
        let power = [63, 64, 40];
        let hopper @ [x, y, z] = [64, 64, 40];
        let device = [65, 64, 40];
        let watcher = [64, 64, 41];
        let redstone = BlockState::new("minecraft:redstone_block");
        let state = BlockState::new(HOPPER)
            .with_property("facing", "west")
            .with_property("enabled", "true");
        let expected = if disabled { "true" } else { "false" };
        assert!(world.set_block(&view, power, redstone.clone())?);
        assert!(world.set_block(&view, hopper, state)?);
        assert_eq!(property(&view, hopper, "enabled"), expected);
        assert!(world.set_block(&view, device, placement::comparator(-90.))?);
        let observer = BlockState::new("minecraft:observer")
            .with_property("facing", "north")
            .with_property("powered", "false");
        assert!(world.set_block(&view, watcher, observer)?);
        let mut items = vec![None; 5];
        items[4] = Some(Item::new("stone", 64)?);
        world
            .write_container(&view, hopper, view.chunk(EDGE).unwrap(), items, false)?
            .unwrap();
        world.call(CENTER, |_| ())?;
        let read = || {
            view.chunk(EDGE)
                .unwrap()
                .hopper(x, y, z, world.registry.as_ref().unwrap())
        };
        let stored = read()?;
        assert_eq!(stored.slots[4], Some(Item::new("stone", 64)?));
        // One full stack among five slots. Inventory edits alone do not
        // pulse an observer, but changing the enabled property does.
        assert_eq!(delay(&view, watcher), None);
        assert_eq!(delay(&view, device), Some(2));
        advance(&world, 2);
        assert_eq!(output(&view, device), 3);
        assert!(world.set_block(&view, power, BlockState::new("minecraft:air"))?);
        assert_eq!(property(&view, hopper, "enabled"), "true");
        assert_eq!(delay(&view, watcher), (!disabled).then_some(2));
        assert!(world.set_block(&view, power, redstone)?);
        assert_eq!(property(&view, hopper, "enabled"), expected);
        assert_eq!(property(&view, hopper, "facing"), "west");
        assert_eq!(read()?, stored);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn hopper_release_defers_observer_until_the_write_finishes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let button = [64, 64, 47];
    let hopper = [64, 64, 48];
    let watcher = [63, 64, 48];
    // Each device is in its own chunk. The observer cannot see the
    // button directly, and was absent when the hopper first locked.
    assert!(world.set_block(&view, button, floor("minecraft:stone_button"))?);
    assert!(
        world.set_block(
            &view,
            hopper,
            BlockState::new(crate::chunk::HOPPER)
                .with_property("facing", "down")
                .with_property("enabled", "true"),
        )?
    );
    interact(&world, &view, button);
    assert_eq!(property(&view, hopper, "enabled"), "false");
    assert!(
        world.set_block(
            &view,
            watcher,
            BlockState::new("minecraft:observer")
                .with_property("facing", "east")
                .with_property("powered", "false"),
        )?
    );
    assert_eq!(delay(&view, watcher), None);
    let token = world.call(CENTER, move |chunks| {
        chunks.get_mut(&chunk(hopper)).unwrap().begin_write()
    })?;
    advance(&world, 20);
    assert_eq!(property(&view, button, "powered"), "false");
    assert_eq!(property(&view, hopper, "enabled"), "false");
    assert_eq!(delay(&view, watcher), None);
    drop(token);

    let circuits = world.circuit.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| {
        let loaded = chunks.get_mut(&chunk(hopper)).unwrap();
        let deferred = std::mem::take(&mut loaded.circuit.deferred);
        circuits
            .get()
            .unwrap()
            .run_active(chunks, ground.get().unwrap(), vec![EDGE], deferred)
    })??;
    assert_eq!(property(&view, hopper, "enabled"), "true");
    assert_eq!(delay(&view, watcher), Some(2));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry and loot tables"]
fn door_owner_rechecks_both_halves_and_drops_once() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};
    const FLOOR: Pos = [47, 63, 40];
    const BASE: Pos = [47, 64, 40];
    const TOP: Pos = [47, 65, 40];
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = start(dir.path(), false);
    world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
    let view = manual_view(&world);
    let player = Roster::default()
        .reserve(
            &world,
            &Profile {
                name: "Builder".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let item = Item::new("oak_door", 1)?;
    let air = BlockState::new("minecraft:air");
    let hit = [0.5, 0.5];
    let preview = world
        .door_placement(&view, BASE, &item.id, 0., hit)
        .unwrap();
    let place = || {
        world.compare_and_set(
            &view,
            BASE,
            air.clone(),
            preview.clone(),
            &player,
            events::Action::Place(BlockPlacement {
                door: Some((0., hit)),
                against: FLOOR,
                hand: 0,
                item: item.clone(),
            }),
        )
    };
    let check_pair = |order: [Pos; 2]| -> io::Result<()> {
        let updates = view.changes()?.collect::<Vec<_>>();
        assert_eq!(updates.iter().map(|e| e.pos).collect::<Vec<_>>(), order);
        assert_eq!(updates[0].revision + 1, updates[1].revision);
        Ok(())
    };
    let stone = BlockState::new("minecraft:stone");
    assert!(world.set_block(&view, TOP, stone.clone())?);
    assert!(!place()?);
    assert_eq!(view.block(TOP), Some(stone));
    assert!(world.set_block(&view, TOP, air.clone())?);
    let writer = world.call(CENTER, |chunks| {
        chunks.get_mut(&CENTER).unwrap().begin_write()
    })?;
    assert!(!place()?);
    assert_eq!(view.block(BASE), Some(air.clone()));
    assert_eq!(view.changes()?.count(), 2);
    drop(writer);
    assert!(place()?);
    check_pair([BASE, TOP])?;
    interact(&world, &view, TOP);
    check_pair([TOP, BASE])?;
    for pos in [BASE, TOP] {
        assert_eq!(property(&view, pos, "open"), "true");
    }
    let top = view.block(TOP).unwrap();
    let harvest = || {
        world.compare_and_set(
            &view,
            TOP,
            top.clone(),
            air.clone(),
            &player,
            events::Action::Harvest(None),
        )
    };
    assert!(harvest()?);
    assert!(!harvest()?);
    check_pair([TOP, BASE])?;
    assert_eq!(world.drops(CENTER, 0).items.len(), 1);

    assert!(place()?);
    assert!(world.set_block(&view, FLOOR, air.clone())?);
    assert!(!place()?);
    assert_eq!(view.block(BASE), Some(air.clone()));
    assert_eq!(view.block(TOP), Some(air));
    let drops = world.drops(CENTER, 0).items;
    assert_eq!(drops.len(), 2);
    assert!(
        drops
            .values()
            .all(|d| d.item() == Some(&item) && d.pos()[1].floor() == 64.)
    );
    drop(player);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses the assembled block registry"]
fn mounted_java_sticky_piston_extends_and_retracts() -> io::Result<()> {
    use crate::storage::{Compression, RegionChunk, RegionFile, replace_inline};

    let root = tempfile::tempdir()?;
    let region = super::super::tests::java_world(root.path());
    let lever = [-9, 64, 8];
    let base = [-8, 64, 8];
    let front = [-7, 64, 8];
    let target = [-6, 64, 8];
    let center = chunk(base);
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let mut data = RegionFile::open(&region, center.into())?
        .read_chunk(center)?
        .unwrap();
    let stone = BlockState::new("minecraft:stone");
    for ([x, y, z], state) in [
        ([-9, 63, 8], stone.clone()),
        (lever, floor("minecraft:lever")),
        (base, crate::redstone::piston::body(true, 5, false)),
        (front, stone),
    ] {
        data.set_block(x, y, z, state).map_err(io::Error::other)?;
    }
    replace_inline(
        &region,
        RegionChunk {
            chunk: center,
            timestamp: 125,
            compression: Compression::Gzip,
            bytes: &crate::nbt::write_file(&data.into_nbt()).map_err(io::Error::other)?,
        },
    )?;

    let mount = crate::level::MountedJava::primary(root.path())?;
    let (mut world, executor) = World::open_java(mount, &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(center)?;
    let control = world.live.control(center).unwrap();
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(center, |_| ())?;
    world.call(center, |_| ())?;
    assert!(control.is_frozen());
    let settle = |steps| -> io::Result<()> {
        let live = world.live.clone();
        let circuit = world.circuit.clone();
        let mobs = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(center, move |chunks| {
            let power = circuit.get().unwrap();
            let sim = mobs.get().unwrap();
            let ground = ground.get().unwrap();
            power.piston_events(chunks, &live, sim, ground)?;
            for tick in 0..steps {
                power.piston_motion(chunks, &live, sim, ground, tick)?;
            }
            Ok(())
        })?
    };
    interact(&world, &view, lever);
    settle(3)?;
    assert_eq!(property(&view, base, "extended"), "true");
    assert_eq!(*view.block(front).unwrap().name(), "minecraft:piston_head");
    assert_eq!(*view.block(target).unwrap().name(), "minecraft:stone");
    interact(&world, &view, lever);
    settle(3)?;
    assert_eq!(property(&view, base, "extended"), "false");
    assert_eq!(*view.block(front).unwrap().name(), "minecraft:stone");
    assert_eq!(*view.block(target).unwrap().name(), "minecraft:air");
    world.save_chunks()?;
    let saved = RegionFile::open(&region, center.into())?
        .read_chunk(center)?
        .unwrap();
    assert_eq!(
        saved.block(front[0], front[1], front[2]),
        view.block(front).as_ref()
    );
    // Retract after only one motion step. The extending block finishes
    // at its destination and the sticky head returns empty.
    interact(&world, &view, lever);
    settle(1)?;
    assert_eq!(
        *view.block(target).unwrap().name(),
        "minecraft:moving_piston"
    );
    interact(&world, &view, lever);
    settle(3)?;
    assert_eq!(property(&view, base, "extended"), "false");
    assert_eq!(*view.block(front).unwrap().name(), "minecraft:air");
    assert_eq!(*view.block(target).unwrap().name(), "minecraft:stone");
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mounted_redstone_placement_and_pressure_plates_run_on_the_owner() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    const PLATE: Pos = [-6, 64, 8];
    const DUST: Pos = [-7, 64, 8];
    let center = chunk(PLATE);
    farming::java_gameplay_fixture(root.path(), |data| {
        data.set_block(
            PLATE[0],
            PLATE[1],
            PLATE[2],
            BlockState::new("minecraft:stone_pressure_plate").with_property("powered", "false"),
        )
        .map_err(io::Error::other)?;
        data.set_block(
            DUST[0],
            DUST[1] - 1,
            DUST[2],
            BlockState::new("minecraft:stone"),
        )
        .map_err(io::Error::other)?;
        Ok(())
    })?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) =
        World::open_java(crate::level::MountedJava::primary(root.path())?, &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(crate::play::time::Time::start(
        root.path(),
        &registry,
        &world,
        None,
    )?);
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    world.install_circuit(false, 1_000_000, None);
    let (view, _) = world.watch(center)?;
    let dust = BlockState::new("minecraft:redstone_wire")
        .with_property("east", "side")
        .with_property("west", "side")
        .with_property("north", "none")
        .with_property("south", "none")
        .with_property("power", "0");
    assert!(world.set_block(&view, DUST, dust)?);
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [7; 16],
                name: "PlateTest".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let mut pose = world.spawn();
    pose.pos = [-5.5, 64., 8.5];
    pose.grounded = true;
    slot.stage(
        pose,
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while property(&view, PLATE, "powered") != "true" {
        assert!(
            Instant::now() < deadline,
            "mounted pressure plate did not activate"
        );
        world.call(center, |_| ())?;
    }
    assert_eq!(property(&view, DUST, "power"), "15");
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn composter_chance_tiers_exclude_inert_items() {
    use crate::hopper::compost::chance;
    for (item, weight) in [
        ("wheat_seeds", 30),
        ("melon_slice", 50),
        ("apple", 65),
        ("bread", 85),
        ("cake", 100),
    ] {
        assert_eq!(chance(&format!("minecraft:{item}")), Some(weight));
    }
    assert_eq!(chance("minecraft:stone"), None);
}

#[test]
#[ignore = "uses the assembled block registry"]
fn composter_waits_twenty_ticks_then_yields_one_bone_meal() -> io::Result<()> {
    use crate::hopper::compost;
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = start(dir.path(), false);
    let registry = world.registry.clone().unwrap();
    let roster = Roster::default();
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let view = manual_view(&world);
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [8; 16],
                name: "CompostTest".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let mut pose = world.spawn();
    pose.pos = [40.5, 64., 40.5];
    slot.stage(
        pose,
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let pos = [42, 64, 40];
    assert!(world.set_block(&view, pos, compost::state(0))?);
    let seeds = Item::new("wheat_seeds", 1)?;
    let cake = Item::new("cake", 1)?;
    for level in 0..7 {
        let item = if level == 0 { &seeds } else { &cake };
        assert!(world.use_composter(&view, &slot, pos, level, Some(item))?);
        assert_eq!(view.block(pos), Some(compost::state(level + 1)));
    }
    assert_eq!(delay(&view, pos), Some(20));
    assert!(!world.use_composter(&view, &slot, pos, 7, Some(&cake))?);
    let run = |steps| -> io::Result<()> {
        let circuit = world.circuit.clone();
        let mobs = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| {
            let mut index = TickIndex::default();
            for _ in 0..steps {
                circuit.get().unwrap().run_indexed(
                    chunks,
                    ground.get().unwrap(),
                    vec![CENTER],
                    Vec::new(),
                    &mut index,
                    Some(farming::Scheduled {
                        sim: mobs.get().unwrap(),
                        flow: None,
                    }),
                )?;
            }
            Ok(())
        })?
    };
    run(19)?;
    assert_eq!(view.block(pos), Some(compost::state(7)));
    run(1)?;
    assert_eq!(view.block(pos), Some(compost::state(8)));
    assert!(world.use_composter(&view, &slot, pos, 8, None)?);
    assert_eq!(view.block(pos), Some(compost::state(0)));
    let drops = world.drops(CENTER, 0).items;
    assert_eq!(drops.len(), 1);
    assert_eq!(
        drops.values().next().unwrap().item(),
        Some(&Item::new("bone_meal", 1)?)
    );
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn structure_block_redstone_captures_and_places_only_on_rising_edges() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), false);
    let view = manual_view(&world);
    let save = [40, 65, 40];
    let load = [44, 65, 40];
    let source = [40, 66, 40];
    let destination = [44, 66, 40];
    let save_power = [39, 65, 40];
    let load_power = [45, 65, 40];
    let stone = BlockState::new("minecraft:stone");
    let gold = BlockState::new("minecraft:gold_block");
    let power = BlockState::new("minecraft:redstone_block");
    let air = BlockState::new("minecraft:air");
    for (pos, mode) in [(save, "SAVE"), (load, "LOAD")] {
        world.set_block(
            &view,
            pos,
            BlockState::new("minecraft:structure_block")
                .with_property("mode", mode.to_ascii_lowercase()),
        )?;
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
            Arc::make_mut(&mut data).install_template_record(
                pos,
                [
                    ("id", Tag::String("minecraft:structure_block".into())),
                    ("name", Tag::String("minecraft:redstone_capture".into())),
                    ("mode", Tag::String(mode.into())),
                    ("posY", Tag::Int(1)),
                    ("sizeX", Tag::Int(1)),
                    ("sizeY", Tag::Int(1)),
                    ("sizeZ", Tag::Int(1)),
                    ("ignoreEntities", Tag::Byte(1)),
                ]
                .into_iter()
                .collect(),
            )
        })??;
    }
    world.set_block(&view, source, gold.clone())?;
    world.set_block(&view, save_power, power.clone())?;
    world.set_block(&view, source, stone.clone())?;
    world.set_block(&view, load_power, power.clone())?;
    assert_eq!(view.block(destination), Some(gold));
    world.set_block(&view, destination, air.clone())?;
    assert_eq!(view.block(destination), Some(air.clone()));
    world.set_block(&view, save_power, air.clone())?;
    world.set_block(&view, save_power, power.clone())?;
    world.set_block(&view, load_power, air)?;
    world.set_block(&view, load_power, power)?;
    assert_eq!(view.block(destination), Some(stone));
    assert!(!dir.path().join("generated").exists());
    executor.shutdown().unwrap();
    Ok(())
}
