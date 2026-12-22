use super::*;
use crate::datapack::{DataPackOverlay, tests::write_pack};
use crate::player_data::Item;
use serde_json::json;

pub(super) const COLUMN: ChunkPos = ChunkPos::new(0, 0);

pub(super) fn world(
    root: &Path,
    tables: &[(&str, &str)],
    mut settings: PlaySettings,
) -> io::Result<(World, Executor, Roster)> {
    let (mut world, executor) = World::open(root, TickRate::default())?;
    if !tables.is_empty() {
        write_pack(root, "live_rewards", None, tables)?;
    }
    let packs = DataPackOverlay::discover(root, &[], &[])?;
    assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
    let registry = Arc::new(
        RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?
            .with_datapacks(&packs.overlay)?,
    );
    let loot = crate::loot::LootTables::default().with_datapacks(&packs.overlay, &registry);
    settings.loot = Some(Arc::new(loot));
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        root,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root, &registry, &world, None)?);
    world.install_mobs(root, registry, roster.entities(), &settings, false)?;
    Ok((world, executor, roster))
}

fn gifts() -> Vec<(&'static str, Kind, &'static str)> {
    vec![
        (
            "gameplay/armadillo_shed",
            Kind::Armadillo,
            "minecraft:diamond",
        ),
        ("gameplay/chicken_lay", Kind::Chicken, "minecraft:emerald"),
        ("gameplay/panda_sneeze", Kind::Panda, "minecraft:gold_ingot"),
        (
            "gameplay/sniffer_digging",
            Kind::Sniffer,
            "minecraft:iron_ingot",
        ),
        (
            "gameplay/turtle_grow",
            Kind::Turtle,
            "minecraft:copper_ingot",
        ),
    ]
}

fn table(item: &str, set: &str, conditions: Vec<serde_json::Value>) -> String {
    json!({
        "type":set,
        "pools":[{"rolls":1, "conditions":conditions, "entries":[{"type":"minecraft:item","name":item}]}],
    }).to_string()
}

fn reward_files(tables: &[(String, String)]) -> Vec<(&str, &str)> {
    tables
        .iter()
        .map(|(path, body)| (path.as_str(), body.as_str()))
        .collect()
}

#[test]
fn resident_tick_drops_override_eggs_growth_scutes_seeds_and_panda_gifts() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let gifts = gifts();
    let tables: Vec<_> = gifts
        .iter()
        .map(|(key, kind, item)| {
            (
                format!("minecraft/loot_table/{key}.json"),
                table(
                    item,
                    "minecraft:gift",
                    vec![json!({
                        "type":"minecraft:entity_properties","entity":"this",
                        "predicate":{"minecraft:entity_type":kind.id()}
                    })],
                ),
            )
        })
        .collect();
    let (world, executor, _roster) =
        world(root.path(), &reward_files(&tables), PlaySettings::default())?;
    let (view, _) = world.watch(COLUMN)?;
    let residents = world.mobs.clone();
    let live = world.live.clone();
    let ground = world.ground.clone();
    let kinds: Vec<_> = gifts.iter().map(|(_, kind, _)| *kind).collect();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        for (index, kind) in kinds.into_iter().enumerate() {
            let pose = EntityPose {
                pos: [2.5 + 2.5 * index as f64, 64., 4.5],
                grounded: true,
                ..Default::default()
            };
            let mut mob = Mob::new(sim.allocate()?, kind, pose, true)?;
            mob.silent = true;
            match kind {
                Kind::Armadillo => mob.armadillo.as_mut().unwrap().scute_time = 1,
                Kind::Chicken => mob.egg_time = 1,
                Kind::Panda => {
                    let panda = mob.panda.as_mut().unwrap();
                    panda.flags = 2;
                    panda.sneeze = 20;
                }
                Kind::Sniffer => {
                    mob.ticks = 119;
                    mob.brain.repath_delay = 1;
                    mob.sniffer.as_mut().unwrap().transition_to(
                        crate::entity_animals_variants::sniffer::State::Digging,
                        0,
                        &mut Vec::new(),
                    );
                }
                Kind::Turtle => mob.age = -1,
                _ => unreachable!(),
            }
            sim.state.lock().unwrap().insert(mob);
        }
        assert!(chunks.ticks_entities(&live, COLUMN));
        sim.tick_residents(
            chunks,
            &live,
            ground.get().unwrap(),
            None,
            &mut leads::Knots::default(),
        )
    })??;
    let snapshot = world.drops(COLUMN, 0);
    let mut items: Vec<_> = snapshot
        .items
        .values()
        .map(|drop| {
            let item = drop.item().unwrap();
            (item.id.as_str(), item.count)
        })
        .collect();
    items.sort_unstable();
    let mut expected: Vec<_> = gifts.into_iter().map(|(_, _, item)| (item, 1)).collect();
    expected.sort_unstable();
    assert_eq!(items, expected);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn shearing_and_brushing_publish_overrides_and_keep_the_shear_callback() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let tables: Vec<_> = [
        ("shearing/sheep/white", "minecraft:diamond", Kind::Sheep),
        ("shearing/mooshroom", "minecraft:emerald", Kind::Mooshroom),
        ("shearing/snow_golem", "minecraft:gold_ingot", Kind::SnowGolem),
        ("brush/armadillo", "minecraft:iron_ingot", Kind::Armadillo),
    ].into_iter().map(|(key, item, kind)| {
        let brush = kind == Kind::Armadillo;
        let mut conditions = vec![
            json!({"type":"minecraft:match_tool","predicate":{"items":if brush {"minecraft:brush"} else {"minecraft:shears"}}}),
            json!({"type":"minecraft:entity_properties","entity":if brush {"target_entity"} else {"this"},
                "predicate":{"minecraft:entity_type":kind.id()}}),
        ];
        if brush {
            conditions.push(json!({"type":"minecraft:entity_properties","entity":"interacting_entity",
                "predicate":{"minecraft:entity_type":"minecraft:player"}}));
        }
        (format!("minecraft/loot_table/{key}.json"),
         table(item, if brush {"minecraft:entity_interact"} else {"minecraft:shearing"}, conditions))
    }).collect();

    let (send, receive) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        shear_entity_events: Some(Arc::new(move |event| {
            send.send((event.mob.kind, event.drops.clone())).unwrap();
            Some(event.drops)
        })),
        ..Default::default()
    };
    let (world, executor, roster) = world(root.path(), &reward_files(&tables), settings)?;
    let (view, _) = world.watch(COLUMN)?;
    let actor = roster
        .reserve(
            &world,
            &Profile {
                name: "Shearer".into(),
                id: [4; 16],
                properties: vec![],
            },
        )?
        .unwrap();
    let pos = [8.5, 64., 8.5];
    actor.stage(
        roster::Pose {
            pos,
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    actor.move_to(COLUMN)?;
    actor.set_mob_active(true);
    for (kind, reward) in [
        (Kind::Sheep, "minecraft:diamond"),
        (Kind::Mooshroom, "minecraft:emerald"),
        (Kind::SnowGolem, "minecraft:gold_ingot"),
        (Kind::Armadillo, "minecraft:iron_ingot"),
    ] {
        let residents = world.mobs.clone();
        let entity = world.call(COLUMN, move |_| -> io::Result<i32> {
            let sim = residents.get().unwrap();
            let id = sim.allocate()?;
            let mob = Mob::new(
                id,
                kind,
                EntityPose {
                    pos,
                    ..Default::default()
                },
                true,
            )?;
            sim.state.lock().unwrap().insert(mob);
            Ok(id)
        })??;
        let brush = kind == Kind::Armadillo;
        let tool = Item::new(
            if brush {
                "minecraft:brush"
            } else {
                "minecraft:shears"
            },
            1,
        )?;
        let result = world.use_animal(
            &view,
            husbandry::AnimalUse {
                entity,
                eye: pos,
                reach: 5.,
                origin: pos,
                actor: &actor,
                offhand: false,
                stack: &tool,
                action: if brush {
                    husbandry::AnimalAction::Brush
                } else {
                    husbandry::AnimalAction::Shear(false)
                },
            },
        )?;
        assert!(result.is_some(), "{}", kind.id());
        if !brush {
            assert_eq!(
                receive.try_recv().unwrap(),
                (kind.id(), vec![Item::new(reward, 1)?])
            );
        }
        assert!(
            world
                .drops(COLUMN, 0)
                .items
                .values()
                .any(|drop| { drop.item().is_some_and(|item| item.id == reward) }),
            "{}",
            kind.id()
        );
    }
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn bundled_tables_keep_variant_drops_and_the_stock_fishing_roll() -> io::Result<()> {
    use crate::random::XoroshiroRandomSource;

    let root = tempfile::tempdir()?;
    let (world, executor, _roster) = world(root.path(), &[], PlaySettings::default())?;
    let sim = world.mobs.get().unwrap();
    let registry = &sim.registry;
    let loot = sim.loot.as_ref().unwrap();
    let pos = [8.5, 64., 8.5];
    let roll = |key: &str, reward: LiveReward<'_>| {
        loot.live_reward(
            key,
            registry,
            reward,
            LiveLootLocation {
                dimension: "minecraft:overworld",
                chunk: None,
                biome: "minecraft:plains",
            },
            |sequence, roll| {
                let mut rng = XoroshiroRandomSource::for_sequence(0, sequence);
                roll(&mut rng)
            },
        )
    };
    let pose = EntityPose {
        pos,
        ..Default::default()
    };
    let mut chicken = Mob::new(1, Kind::Chicken, pose, true)?;
    for variant in crate::mobs::ChickenVariant::ALL {
        chicken.chicken_variant = variant;
        assert_eq!(
            roll("minecraft:gameplay/chicken_lay", LiveReward::Gift(&chicken))?,
            [Item::new(variant.egg(), 1)?]
        );
    }
    let shears = Item::new("minecraft:shears", 1)?;
    let mut mooshroom = Mob::new(2, Kind::Mooshroom, pose, true)?;
    mooshroom.mooshroom_variant = crate::entity_animals_variants::cow::MushroomVariant::Brown;
    assert_eq!(
        roll(
            "minecraft:shearing/mooshroom",
            LiveReward::Shearing(&mooshroom, &shears)
        )?,
        vec![Item::new("minecraft:brown_mushroom", 1)?; 5]
    );
    let mut sheep = Mob::new(3, Kind::Sheep, pose, true)?;
    sheep.wool_color = 14;
    let wool = roll(
        "minecraft:shearing/sheep",
        LiveReward::Shearing(&sheep, &shears),
    )?;
    assert!((1..=3).contains(&wool.len()));
    assert!(
        wool.iter()
            .all(|stack| stack.id == "minecraft:red_wool" && stack.count == 1)
    );

    let enchanting =
        crate::enchanting::Enchanting::load(crate::enchanting::VANILLA_ENCHANTING, registry)?
            .loot_rules(registry)?;
    let rod = Item::new("minecraft:fishing_rod", 1)?;
    let chunk = crate::storage::flat_chunk(COLUMN);
    for (open_water, jungle, luck) in [(false, false, 0.), (true, false, 2.5), (true, true, -3.)] {
        let mut stock_rng = XoroshiroRandomSource::new(3);
        let mut table_rng = stock_rng.clone();
        for _ in 0..400 {
            let expected = crate::loot::fishing::roll(
                &mut stock_rng,
                crate::loot::fishing::Context {
                    registry,
                    enchanting: &enchanting,
                    open_water,
                    jungle,
                    luck,
                },
            )?;
            let got = loot.live_reward(
                "minecraft:gameplay/fishing",
                registry,
                LiveReward::Fishing {
                    id: 4,
                    pos,
                    tool: &rod,
                    open_water,
                    luck,
                },
                LiveLootLocation {
                    dimension: "minecraft:overworld",
                    chunk: Some(&chunk),
                    biome: if jungle {
                        "minecraft:jungle"
                    } else {
                        "minecraft:plains"
                    },
                },
                |_, roll| roll(&mut table_rng),
            )?;
            assert_eq!(got, expected);
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn dispenser_brush_rolls_the_live_interaction_table_without_a_player() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let table = table(
        "minecraft:amethyst_shard",
        "minecraft:entity_interact",
        vec![
            json!({"type":"minecraft:match_tool","predicate":{"items":"minecraft:brush"}}),
            json!({"type":"minecraft:entity_properties","entity":"target_entity",
            "predicate":{"minecraft:entity_type":"minecraft:armadillo"}}),
            json!({"type":"minecraft:inverted","term":{"type":"minecraft:entity_properties",
            "entity":"interacting_entity","predicate":{}}}),
        ],
    );
    let (world, executor, _roster) = world(
        root.path(),
        &[("minecraft/loot_table/brush/armadillo.json", &table)],
        PlaySettings::default(),
    )?;
    world.install_circuit(false, 1_000_000, None);
    let (view, _) = world.watch(COLUMN)?;
    let residents = world.mobs.clone();
    let circuit = world.circuit.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let mob = Mob::new(
            sim.allocate()?,
            Kind::Armadillo,
            EntityPose {
                pos: [9.5, 64., 8.5],
                ..Default::default()
            },
            true,
        )?;
        sim.state.lock().unwrap().insert(mob);
        let pos @ [x, y, z] = [8, 64, 8];
        let mut slots = vec![None; 9];
        slots[0] = Some(Item::new("minecraft:brush", 1)?);
        let source = {
            let loaded = chunks.get_mut(&COLUMN).unwrap();
            let mut source = loaded.chunk.read().unwrap().clone();
            let data = Arc::make_mut(&mut source);
            data.set_block(
                x,
                y,
                z,
                BlockState::new("minecraft:dispenser")
                    .with_property("facing", "east")
                    .with_property("triggered", "false"),
            )
            .map_err(io::Error::other)?;
            assert!(StorageGrid::DISPENSER.write(data, pos, &slots, &sim.registry)?);
            loaded.replace(source.clone());
            source
        };
        let outcome = farming::dispense::Device {
            pos,
            face: 5,
            source: &source,
            slots: &slots,
            slot: 0,
        }
        .run(
            farming::Scheduled { sim, flow: None },
            chunks,
            ground.get().unwrap(),
            circuit.get().unwrap(),
            &live,
        )?;
        assert!(matches!(outcome, farming::dispense::Outcome::Handled));
        Ok(())
    })??;
    assert!(world.drops(COLUMN, 0).items.values().any(|drop| {
        drop.item()
            .is_some_and(|item| item.id == "minecraft:amethyst_shard")
    }));
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
