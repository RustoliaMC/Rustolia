use super::*;
use std::io::Cursor;

fn with_player(
    run: impl FnOnce(&mut Player, &mut Session<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    world.install_circuit(false, 1_000_000, None);
    world.install_fluids(Arc::new(crate::fluids::Fluids::load(
        crate::fluids::VANILLA_FLUIDS,
        &registry,
    )?));
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        id: [3; 16],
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
    session.revisions.insert(CENTER, 0);
    let mut player = Player {
        abilities: PlayerAbilities::new(GameMode::Creative),
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.pose.pos = [44.5, 65., 40.5];
    player.pose.rotation = [-90., 0.];
    slot.stage(
        player.pose,
        Default::default(),
        GameMode::Creative,
        Default::default(),
    );
    slot.set_mob_active(true);
    let result = run(&mut player, &mut session);
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    result
}

const HERE: [i32; 3] = [47, 65, 40];
const UP: [i32; 3] = [47, 66, 40];
const BELOW: [i32; 3] = [47, 64, 40];

fn light(wet: bool) -> BlockState {
    BlockState::new("minecraft:light")
        .with_property("level", "15")
        .with_property("waterlogged", wet.to_string())
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn placement_uses_clicked_or_adjacent_cell_and_its_fluid() -> io::Result<()> {
    with_player(|player, session| {
        let world = session.world;
        world.set_block(&session.view, BELOW, BlockState::new("minecraft:stone"))?;
        for (old, wet) in [
            (
                BlockState::new("minecraft:water").with_property("level", "0"),
                true,
            ),
            (
                BlockState::new("minecraft:water").with_property("level", "5"),
                false,
            ),
            (
                BlockState::new("minecraft:lava").with_property("level", "0"),
                false,
            ),
            (
                BlockState::new("minecraft:lava").with_property("level", "3"),
                false,
            ),
            (light(true), true),
            (light(false), false),
            (BlockState::new("minecraft:short_grass"), false),
            (
                BlockState::new("minecraft:snow").with_property("layers", "1"),
                false,
            ),
        ] {
            for (name, adjacent) in [
                ("minecraft:stone", HERE),
                ("minecraft:obsidian", UP),
                ("minecraft:lantern", UP),
                ("minecraft:oak_slab", HERE),
                ("minecraft:oak_stairs", UP),
            ] {
                world.set_block(&session.view, HERE, old.clone())?;
                player.inventory[0] = Some(Item::new(name, 1)?);
                assert!(
                    player.place(session, adjacent, 0, 1, [0.5; 3])?,
                    "{old:?} -> {name}"
                );
                let placed = session.view.block(HERE).unwrap();
                assert_eq!(*placed.name(), name);
                if matches!(name, "minecraft:stone" | "minecraft:obsidian") {
                    assert!(placed.property("waterlogged").is_none());
                } else {
                    assert_eq!(
                        *placed.property("waterlogged").unwrap(),
                        if wet { "true" } else { "false" }
                    );
                }
                assert!(session.registry.is_air(&session.view.block(UP).unwrap()));
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn light_click_cycles_sneak_places_adjacent_and_other_items_replace() -> io::Result<()> {
    with_player(|player, session| {
        session.world.set_block(&session.view, HERE, light(true))?;
        let mut packet = vec![0];
        packet.extend(pack(HERE).to_be_bytes());
        packet.push(1);
        packet.extend([0; 15]);
        player.inventory[0] = Some(Item::new("minecraft:light", 1)?);
        player.interact(66, &packet, session)?;
        let cycled = light(true).with_property("level", "0");
        assert_eq!(session.view.block(HERE), Some(cycled.clone()));
        player.motion.shift = true;
        player.interact(66, &packet, session)?;
        assert_eq!(session.view.block(HERE), Some(cycled));
        assert_eq!(session.view.block(UP), Some(light(false)));
        player.motion.shift = false;
        player.inventory[0] = Some(Item::new("minecraft:stone", 1)?);
        player.interact(66, &packet, session)?;
        assert_eq!(
            session.view.block(HERE),
            Some(BlockState::new("minecraft:stone"))
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn sign_replaces_waterlogged_light_and_thick_snow_redirects_placement() -> io::Result<()> {
    with_player(|player, session| {
        let world = session.world;
        world.set_block(&session.view, BELOW, BlockState::new("minecraft:stone"))?;
        let snow = BlockState::new("minecraft:snow").with_property("layers", "2");
        world.set_block(&session.view, HERE, snow.clone())?;
        player.inventory[0] = Some(Item::new("minecraft:dirt", 1)?);
        assert!(player.place(session, UP, 0, 1, [0.5; 3])?);
        assert_eq!(session.view.block(HERE), Some(snow));
        assert_eq!(
            session.view.block(UP),
            Some(BlockState::new("minecraft:dirt"))
        );
        world.set_block(&session.view, HERE, light(true))?;
        player.inventory[0] = Some(Item::new("minecraft:oak_sign", 1)?);
        assert!(player.place(session, UP, 0, 1, [0.5; 3])?);
        let sign = session.view.block(HERE).unwrap();
        assert_eq!(*sign.name(), "minecraft:oak_sign");
        assert_eq!(*sign.property("waterlogged").unwrap(), "true");
        Ok(())
    })
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn companion_cells_and_displaced_plant_halves() -> io::Result<()> {
    with_player(|player, session| {
        let world = session.world;
        let stone = BlockState::new("minecraft:stone");
        let air = BlockState::new("minecraft:air");
        world.set_block(&session.view, BELOW, stone.clone())?;
        for name in [
            "minecraft:tall_grass",
            "minecraft:large_fern",
            "minecraft:tall_seagrass",
        ] {
            for (at, other) in [(HERE, UP), (UP, HERE)] {
                world.set_block(
                    &session.view,
                    HERE,
                    BlockState::new(name).with_property("half", "lower"),
                )?;
                world.set_block(
                    &session.view,
                    UP,
                    BlockState::new(name).with_property("half", "upper"),
                )?;
                player.inventory[0] = Some(Item::new("minecraft:stone", 1)?);
                assert!(player.place(session, redstone::offset(at, 1), 0, 1, [0.5; 3])?);
                assert_eq!(session.view.block(at), Some(stone.clone()));
                let empty = if name == "minecraft:tall_seagrass" {
                    BlockState::new("minecraft:water").with_property("level", "0")
                } else {
                    air.clone()
                };
                assert_eq!(session.view.block(other), Some(empty));
            }
        }
        for (name, other) in [
            ("minecraft:oak_door", UP),
            ("minecraft:red_bed", [48, 65, 40]),
        ] {
            player.inventory[0] = Some(Item::new(name, 1)?);
            world.set_block(&session.view, HERE, light(false))?;
            world.set_block(&session.view, other, stone.clone())?;
            assert!(!player.place(session, HERE, 0, 1, [0.5; 3])?);
            assert_eq!(session.view.block(HERE), Some(light(false)));
            for replace in [
                light(true),
                BlockState::new("minecraft:water"),
                BlockState::new("minecraft:lava"),
                BlockState::new("minecraft:sculk_vein"),
            ] {
                world.set_block(&session.view, HERE, light(false))?;
                world.set_block(&session.view, other, replace)?;
                assert!(player.place(session, HERE, 0, 1, [0.5; 3])?, "{name}");
                assert_eq!(*session.view.block(HERE).unwrap().name(), name);
                assert_eq!(*session.view.block(other).unwrap().name(), name);
                assert!(world.set_block(&session.view, HERE, air.clone())?);
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn portal_collapse_publishes_both_chunks_before_edit_returns() -> io::Result<()> {
    use crate::portal::{Axis, Frame};
    with_player(|_, session| {
        let world = session.world;
        let view = &session.view;
        let air = BlockState::new("minecraft:air");
        let obsidian = BlockState::new("minecraft:obsidian");
        for axis in [Axis::X, Axis::Z] {
            let at = |i, h| match axis {
                Axis::X => [47 + i, 70 + h, 40],
                Axis::Z => [40, 70 + h, 47 + i],
            };
            let frame = Frame {
                min: at(0, 0),
                axis,
                width: 2,
                height: 3,
            };
            let portal = frame.state();
            let sites = || {
                let mut count = 0;
                for [x, _, z] in [at(0, 0), at(1, 0)] {
                    let data = view.chunk(ChunkPos::new(x >> 4, z >> 4)).unwrap();
                    crate::auxiliary::PoiType::visit(&data, false, |_, kind, _| {
                        if kind.id == "minecraft:nether_portal" {
                            count += 1;
                        }
                    });
                }
                count
            };
            for p in (0..2)
                .flat_map(|i| [at(i, -1), at(i, 3)])
                .chain((0..3).flat_map(|h| [at(-1, h), at(2, h)]))
            {
                world.set_block(view, p, obsidian.clone())?;
            }
            let interior = at(1, 1);
            for (pos, change) in [
                (at(0, -1), air.clone()),
                (at(1, 3), air.clone()),
                (at(-1, 1), air.clone()),
                (at(2, 2), air.clone()),
                (interior, air.clone()),
                (interior, BlockState::new("minecraft:stone")),
                (
                    interior,
                    BlockState::new("minecraft:water").with_property("level", "0"),
                ),
                (
                    interior,
                    BlockState::new("minecraft:lava").with_property("level", "0"),
                ),
            ] {
                let place = BlockPlacement {
                    against: at(0, -1),
                    hand: 0,
                    door: None,
                    item: Item::new("minecraft:flint_and_steel", 1)?,
                };
                assert!(matches!(
                    world.ignite(view, obsidian.clone(), session.slot, 1, place)?,
                    world::farming::Ignition::Lit { .. }
                ));
                let front = redstone::offset(interior, if axis == Axis::X { 2 } else { 4 });
                world.set_block(view, front, obsidian.clone())?;
                world.set_block(view, front, air.clone())?;
                assert!(
                    frame
                        .interior()
                        .all(|p| view.block(p).as_ref() == Some(&portal))
                );
                assert_eq!(sites(), 6);
                view.changes()?.for_each(drop);
                if change == air {
                    assert!(world.compare_and_set(
                        view,
                        pos,
                        view.block(pos).unwrap(),
                        air.clone(),
                        session.slot,
                        events::Action::Break
                    )?);
                } else {
                    assert!(world.set_block(view, pos, change.clone())?);
                }
                assert_eq!(sites(), 0);
                let changes = view.changes()?.collect::<Vec<_>>();
                for p in frame.interior() {
                    let expected = if p == pos { &change } else { &air };
                    assert_eq!(
                        view.block(p).as_ref(),
                        Some(expected),
                        "{axis:?} {pos:?} -> {p:?}"
                    );
                    assert_eq!(
                        changes
                            .iter()
                            .filter(|c| c.pos == p && &c.state == expected && c.relight)
                            .count(),
                        1
                    );
                }
                world.set_block(
                    view,
                    pos,
                    if pos == interior {
                        air.clone()
                    } else {
                        obsidian.clone()
                    },
                )?;
            }
        }
        Ok(())
    })
}
