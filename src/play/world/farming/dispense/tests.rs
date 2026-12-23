use super::*;
use crate::play::{CENTER, PlaySettings, Roster};

pub(in crate::play::world) const SOURCE: Pos = [40, 65, 40];
pub(in crate::play::world) const TARGET: Pos = [41, 65, 40];

const BLOCKS: &[&str] = &[
    "minecraft:air",
    "minecraft:stone",
    "minecraft:grass_block",
    "minecraft:dirt",
    "minecraft:bedrock",
    "minecraft:dispenser",
    "minecraft:chest",
    "minecraft:void_air",
    "minecraft:obsidian",
    "minecraft:cobblestone",
    "minecraft:basalt",
    "minecraft:soul_soil",
    "minecraft:blue_ice",
    "minecraft:water",
    "minecraft:lava",
    "minecraft:mushroom_stem",
    "minecraft:red_mushroom_block",
    "minecraft:brown_mushroom_block",
    "minecraft:dandelion",
    "minecraft:poppy",
    "minecraft:allium",
    "minecraft:azure_bluet",
    "minecraft:red_tulip",
    "minecraft:orange_tulip",
    "minecraft:white_tulip",
    "minecraft:pink_tulip",
    "minecraft:oxeye_daisy",
    "minecraft:cornflower",
    "minecraft:lily_of_the_valley",
    "minecraft:tall_grass",
    "minecraft:short_grass",
    "minecraft:pink_petals",
    "minecraft:wildflowers",
    "minecraft:blue_orchid",
    "minecraft:closed_eyeblossom",
    "minecraft:sculk",
    "minecraft:sculk_vein",
    "minecraft:sculk_sensor",
    "minecraft:sculk_shrieker",
    "minecraft:sponge",
    "minecraft:wet_sponge",
    "minecraft:farmland",
];

// The normal owner installs the growth rules along with resident mobs.
fn growth_tables(registry: &mut RegistrySnapshot) {
    use crate::protocol::{put_string, put_varint};

    let tags = [
        "replaceable_by_trees",
        "mangrove_logs_can_grow_through",
        "mangrove_roots_can_grow_through",
        "logs",
        "cannot_replace_below_tree_trunk",
        "beneath_tree_podzol_replaceable",
        "prevents_nearby_leaf_decay",
        "leaves",
        "flowers",
        "replaceable_by_mushrooms",
        "huge_brown_mushroom_can_place_on",
        "huge_red_mushroom_can_place_on",
        "moss_replaceable",
        "supports_dry_vegetation",
        "supports_cocoa",
        "wither_immune",
        "supports_wither_rose",
        "blocks_lava_fire_spread",
        "sculk_replaceable",
        "sculk_replaceable_world_gen",
        "sculk_growth_inhibitors",
        "fire",
        "ancient_city_replaceable",
        "features_cannot_replace",
    ];
    let mut packet = vec![2];
    put_string(&mut packet, "minecraft:block");
    put_varint(&mut packet, tags.len() + 3);
    for tag in tags {
        put_string(&mut packet, &format!("minecraft:{tag}"));
        packet.push(0);
    }
    for tag in ["wall_corals", "underwater_bonemeals", "coral_blocks"] {
        put_string(&mut packet, &format!("minecraft:{tag}"));
        packet.extend([1, 1]); // The registry's stone block supplies an unused palette entry.
    }
    put_string(&mut packet, "minecraft:item");
    packet.push(0);
    registry.test_packet(14, packet);

    let faces = ["down", "east", "north", "south", "up", "west"];
    let stem = registry
        .default_block_state("minecraft:mushroom_stem")
        .unwrap();
    for face in faces {
        registry.test_block_property(
            stem,
            face,
            if matches!(face, "down" | "up") {
                "false"
            } else {
                "true"
            },
        );
    }
    for name in [
        "minecraft:brown_mushroom_block",
        "minecraft:red_mushroom_block",
    ] {
        let base = registry.default_block_state(name).unwrap();
        for face in faces {
            registry.test_block_property(base, face, "false");
        }
        let mut palette = vec![base];
        for face in &faces[1..] {
            let variants = palette
                .iter()
                .map(|&id| registry.test_block_variant(id, face, "true"))
                .collect::<Vec<_>>();
            palette.extend(variants);
        }
    }
    for name in ["minecraft:pink_petals", "minecraft:wildflowers"] {
        let base = registry.default_block_state(name).unwrap();
        registry.test_block_property(base, "facing", "north");
        registry.test_block_property(base, "flower_amount", "1");
        for side in ["north", "east", "south", "west"] {
            let facing = if side == "north" {
                base
            } else {
                registry.test_block_variant(base, "facing", side)
            };
            for amount in ["2", "3", "4"] {
                registry.test_block_variant(facing, "flower_amount", amount);
            }
        }
    }
}

fn sculk_states(registry: &mut RegistrySnapshot) {
    for (name, fixed, toggles) in [
        (
            "minecraft:sculk_vein",
            &[("waterlogged", "false")][..],
            &["down", "east", "north", "south", "up", "west"][..],
        ),
        (
            "minecraft:sculk_sensor",
            &[
                ("power", "0"),
                ("sculk_sensor_phase", "inactive"),
                ("waterlogged", "false"),
            ][..],
            &[][..],
        ),
        (
            "minecraft:sculk_shrieker",
            &[("shrieking", "false"), ("waterlogged", "false")][..],
            &["can_summon"][..],
        ),
    ] {
        let base = registry.default_block_state(name).unwrap();
        let mut fields = fixed.to_vec();
        fields.extend(toggles.iter().map(|&key| (key, "false")));
        fields.sort_unstable();
        for (key, value) in fields {
            registry.test_block_property(base, key, value);
        }
        let mut palette = vec![base];
        for key in toggles {
            let variants = palette
                .iter()
                .map(|&id| registry.test_block_variant(id, key, "true"))
                .collect::<Vec<_>>();
            palette.extend(variants);
        }
        for dry in palette {
            let wet = registry.test_block_variant(dry, "waterlogged", "true");
            registry.test_water_source(wet);
        }
    }
}

fn encode_table(
    magic: &[u8; 4],
    registry: &RegistrySnapshot,
    rows: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    let mut bytes = magic.to_vec();
    for n in [
        1,
        registry.protocol_version(),
        registry.data_version(),
        registry.block_states().len() as u32,
    ] {
        bytes.extend(n.to_be_bytes());
    }
    rows(&mut bytes);
    let mut crc = flate2::Crc::new();
    crc.update(&bytes);
    bytes.extend(crc.sum().to_be_bytes());
    bytes
}

pub(in crate::play::world) fn world(
    dir: &Path,
    mut settings: PlaySettings,
) -> io::Result<(World, Executor, Roster, Arc<RegistrySnapshot>)> {
    let mut registry = crate::registry::terrain_registry(&BLOCKS[1..]);
    registry.test_table("minecraft:block", BLOCKS);
    registry.test_table(
        "minecraft:block_entity_type",
        &["minecraft:dispenser", "minecraft:chest"],
    );
    registry.test_items(&[
        (SHEARS, 1, 238),
        (EMPTY, 16, 0),
        (WATER, 1, 0),
        ("minecraft:stone", 64, 0),
        ("minecraft:lead", 64, 0),
        ("minecraft:emerald", 64, 0),
        ("minecraft:white_wool", 64, 0),
        ("minecraft:iron_helmet", 1, 165),
        ("minecraft:diamond_helmet", 1, 363),
        ("minecraft:armor_stand", 16, 0),
    ]);
    registry.test_table(
        "minecraft:data_component_type",
        &[Item::EQUIPPABLE, "minecraft:custom_name"],
    );
    registry.test_table(
        "minecraft:sound_event",
        &[
            "minecraft:item.armor.equip_generic",
            "minecraft:item.shears.snip",
        ],
    );
    registry.test_table(
        "minecraft:world_clock",
        &["minecraft:overworld", "minecraft:the_end"],
    );
    registry.test_table("minecraft:timeline", &["minecraft:day"]);
    let mut timeline = Vec::new();
    crate::protocol::put_string(&mut timeline, "minecraft:timeline");
    timeline.push(1);
    crate::protocol::put_string(&mut timeline, "minecraft:day");
    timeline.push(1);
    let day = crate::nbt::Tag::Compound(
        [
            (
                "clock",
                crate::nbt::Tag::String("minecraft:overworld".into()),
            ),
            ("period_ticks", crate::nbt::Tag::Int(24_000)),
        ]
        .into_iter()
        .collect(),
    );
    timeline.extend(crate::nbt::write_network(&day).map_err(io::Error::other)?);
    registry.test_packet(7, timeline);
    growth_tables(&mut registry);
    sculk_states(&mut registry);

    let grass = registry
        .default_block_state("minecraft:grass_block")
        .unwrap();
    registry.test_block_property(grass, "snowy", "false");
    let dispenser = registry.default_block_state("minecraft:dispenser").unwrap();
    registry.test_block_entity(dispenser);
    registry.test_block_property(dispenser, "facing", "east");
    let dry = registry.default_block_state("minecraft:chest").unwrap();
    registry.test_block_entity(dry);
    for (key, value) in [
        ("facing", "north"),
        ("type", "single"),
        ("waterlogged", "false"),
    ] {
        registry.test_block_property(dry, key, value);
    }
    let wet = registry.test_block_variant(dry, "waterlogged", "true");
    registry.test_water_source(wet);
    let farmland = registry.default_block_state("minecraft:farmland").unwrap();
    registry.test_block_property(farmland, "moisture", "0");
    for name in ["minecraft:water", "minecraft:lava"] {
        let base = registry.default_block_state(name).unwrap();
        registry.test_block_property(base, "level", "0");
        if name == "minecraft:water" {
            registry.test_water_source(base);
        }
        for level in 1..16 {
            registry.test_block_variant(base, "level", &level.to_string());
        }
    }

    let targets = encode_table(b"RTGT", &registry, |bytes| {
        for (id, block) in registry.block_states().iter().enumerate() {
            bytes.extend(
                (registry.id("minecraft:block", &block.name).unwrap() as u16).to_be_bytes(),
            );
            bytes.push(if id as u32 == dry {
                4 | 8 | 16 | 32
            } else if id as u32 == wet {
                4 | 16 | 32
            } else {
                0
            });
            bytes.extend([0; 14]);
        }
        bytes.extend(1u32.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
    });
    settings.targeting = Some(Arc::new(crate::targeting::Targeting::from_bytes(
        &targets, &registry,
    )?));

    let fluids = encode_table(b"RFLD", &registry, |bytes| {
        for (id, block) in registry.block_states().iter().enumerate() {
            bytes.extend(
                (registry.id("minecraft:block", &block.name).unwrap() as u16).to_be_bytes(),
            );
            bytes.extend(
                (registry.block_metadata(id as u32).unwrap().fluid_state as u16).to_be_bytes(),
            );
            let flags = match block.name.as_str() {
                "minecraft:stone" => 2u16,
                "minecraft:chest" => 16,
                _ => 0,
            };
            bytes.extend(flags.to_be_bytes());
            bytes.extend(if id as u32 == dry { wet } else { u32::MAX }.to_be_bytes());
            bytes.extend([0; 12]);
        }
        bytes.extend(1u32.to_be_bytes());
        bytes.push(1);
    });
    let fluids = Arc::new(crate::fluids::Fluids::from_bytes(&fluids, &registry)?);
    let registry = Arc::new(registry);
    let (mut world, executor) = World::configured(dir, &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir, &registry, &world, None)?);
    world.install_fluids(fluids);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(dir, registry.clone(), roster.entities(), &settings, false)?;
    Ok((world, executor, roster, registry))
}

pub(in crate::play::world) fn init(
    chunks: &Chunks,
    registry: &RegistrySnapshot,
    stack: Item,
) -> io::Result<()> {
    let [x, y, z] = SOURCE;
    let mut chunk = chunks[&CENTER].chunk.write().unwrap();
    let data = Arc::make_mut(&mut chunk);
    data.set_block(
        x,
        y,
        z,
        BlockState::new("minecraft:dispenser").with_property("facing", "east"),
    )
    .map_err(io::Error::other)?;
    let mut slots = vec![None; StorageGrid::DISPENSER.capacity()];
    slots[0] = Some(stack);
    assert!(StorageGrid::DISPENSER.write(data, SOURCE, &slots, registry)?);
    Ok(())
}

pub(in crate::play::world) fn activate(
    chunks: &mut Chunks,
    sim: &mobs::Simulation,
    ground: &ground::Ground,
    flow: &liquid::Simulation,
    power: &circuit::Simulation,
    live: &Arc<TickWorld>,
) -> io::Result<Item> {
    let source = chunks[&CENTER].chunk.read().unwrap().clone();
    let slots = StorageGrid::DISPENSER.read(&source, SOURCE, &sim.registry)?;
    let outcome = Device {
        pos: SOURCE,
        face: 5,
        source: &source,
        slots: &slots,
        slot: 0,
    }
    .run(
        Scheduled {
            sim,
            flow: Some(flow),
        },
        chunks,
        ground,
        power,
        live,
    )?;
    assert!(matches!(outcome, Outcome::Handled));
    let source = chunks[&CENTER].chunk.read().unwrap();
    Ok(
        StorageGrid::DISPENSER.read(&source, SOURCE, &sim.registry)?[0]
            .clone()
            .unwrap(),
    )
}

#[test]
fn dispenser_bucket_round_trip_preserves_chest_inventory_and_schedules_water() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor, _roster, registry) = world(dir.path(), PlaySettings::default())?;
    let (view, _) = world.watch(CENTER)?;
    let (mobs, ground, flow, power, live) = (
        world.mobs.clone(),
        world.ground.clone(),
        world.liquid.clone(),
        world.circuit.clone(),
        world.live.clone(),
    );
    world.call(CENTER, move |chunks| -> io::Result<()> {
        init(chunks, &registry, Item::new(WATER, 1)?)?;
        let [x, y, z] = TARGET;
        let dry = BlockState::new("minecraft:chest")
            .with_property("facing", "north")
            .with_property("type", "single")
            .with_property("waterlogged", "false");
        let expected = {
            let mut chunk = chunks[&CENTER].chunk.write().unwrap();
            let data = Arc::make_mut(&mut chunk);
            data.set_block(x, y, z, dry.clone()).map_err(io::Error::other)?;
            let mut slots = vec![None; StorageGrid::SINGLE_CHEST.capacity()];
            slots[7] = Some(Item::new("minecraft:stone", 9)?);
            assert!(StorageGrid::SINGLE_CHEST.write(data, TARGET, &slots, &registry)?);
            let mut record = data.tile_record(TARGET, "minecraft:chest")?.clone();
            record.insert("Lock", crate::nbt::Tag::String("locked".into()));
            data.replace_tile_record(TARGET, "minecraft:chest", record.clone())?;
            record
        };

        for (remainder, wet) in [(EMPTY, true), (WATER, false)] {
            let slot = activate(
                chunks, mobs.get().unwrap(), ground.get().unwrap(), flow.get().unwrap(),
                power.get().unwrap(), &live,
            )?;
            assert_eq!(slot, Item::new(remainder, 1)?);
            let chunk = chunks[&CENTER].chunk.read().unwrap();
            let expected_state = dry.clone().with_property("waterlogged", if wet { "true" } else { "false" });
            assert_eq!(chunk.block(x, y, z), Some(&expected_state));
            assert_eq!(chunk.tile_record(TARGET, "minecraft:chest")?, &expected);
            if wet {
                assert!(chunk.fluid_ticks().map_err(io::Error::other)?.iter().any(|tick| matches!(tick,
                    crate::nbt::Tag::Compound(fields) if fields.get("i") == Some(&crate::nbt::Tag::String("minecraft:water".into()))
                        && fields.get("x") == Some(&crate::nbt::Tag::Int(x))
                        && fields.get("y") == Some(&crate::nbt::Tag::Int(y))
                        && fields.get("z") == Some(&crate::nbt::Tag::Int(z))
                )));
            }
        }
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
