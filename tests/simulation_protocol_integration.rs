#![forbid(unsafe_code)]

use rustolia::auxiliary::{EntityPose, EntityRecord};
use rustolia::chunk::{BlockState, ChunkData, DATA_VERSION};
use rustolia::components::predicates::{EmptyContext, HolderSet};
use rustolia::data_core::DataGenerator;
use rustolia::entity_core::EntityTypeIds;
use rustolia::gametest::{
    EnvironmentHolder, EnvironmentRegistry, FunctionGameTestInstance, GameTestBatchFactory,
    GameTestEnvironments, GameTestInstance, GameTestRunner, GameTestTicker, GlobalPos,
    LogTestReporter, MemoryGameTestWorld, TestData, TestFunction, TestFunctionRegistry,
};
use rustolia::generation::VanillaGameplayData;
use rustolia::loot::generate_items;
use rustolia::loot_tables::{LootContextParamSets, LootParams, LootRegistry, LootTable, LootWorld};
use rustolia::nbt::{self, Tag};
use rustolia::network_core::PacketWriter;
use rustolia::predicates::{
    entity::EntityContext,
    world::{BlockEntityView, BlockPos, Position, PropertyDomain, StateKind, WorldView},
};
use rustolia::protocol::{Connection, VERSION};
use rustolia::protocol_game::{
    ClientboundBlockUpdatePacket, ClientboundGamePacket, GameProtocolContext, PlayerMoveFlags,
    ServerboundGamePacket, ServerboundMovePlayerPacket, ServerboundMovePlayerPos, Vec3,
};
use rustolia::random::{LegacyRandomSource, RandomSource, RandomState};
use rustolia::region::ChunkPos;
use rustolia::registry::{self, RegistrySnapshot};
use rustolia::world_misc_core::ticks::TickPriority;
use rustolia::world_subsystems::{
    lighting::LightLayer,
    pathfinder::{MobPathTypes, PathType},
};
use std::{
    fs,
    io::Cursor,
    sync::{Arc, OnceLock},
};

#[test]
fn protocol_777_round_trips_typed_play_packets_through_compressed_connections() {
    assert_eq!(VERSION, 777);
    let update = ClientboundGamePacket::BlockUpdate(ClientboundBlockUpdatePacket {
        pos: [-17, -63, 4],
        state_id: 321,
    });
    let mut sender = Connection::new(Cursor::new(Vec::new()));
    sender.set_compression(8);
    sender.send_game(&update).unwrap();
    let mut receiver = Connection::new(Cursor::new(sender.into_inner().into_inner()));
    receiver.set_compression(8);
    assert_eq!(
        receiver
            .receive()
            .unwrap()
            .decode_clientbound_game()
            .unwrap(),
        update
    );

    let movement = ServerboundGamePacket::MovePlayer(ServerboundMovePlayerPacket::Pos(
        ServerboundMovePlayerPos {
            position: Vec3::new(-16.75, -61.0, 4.5),
            flags: PlayerMoveFlags {
                on_ground: true,
                horizontal_collision: false,
            },
        },
    ));
    let context = GameProtocolContext::default();
    let mut sender = Connection::new(Cursor::new(Vec::new()));
    sender.set_compression(8);
    let mut body = movement.encode(context).unwrap();
    sender.send(movement.id() as u32, &body).unwrap();
    body.push(0);
    sender.send(movement.id() as u32, &body).unwrap();
    let mut receiver = Connection::new(Cursor::new(sender.into_inner().into_inner()));
    receiver.set_compression(8);
    assert_eq!(receiver.receive_game(context, None).unwrap(), movement);
    assert!(receiver.receive_game(context, None).is_err());
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn protocol_777_operator_packets_match_canvas_registrations() {
    use rustolia::chunk_wire::ChunkIds;
    use rustolia::protocol_game::{
        ClientboundBlockEntityDataPacket, ClientboundTestInstanceBlockStatus, CommandBlockFlags,
        CommandBlockMode, Component, Rotation, ServerboundSetCommandBlockPacket,
        ServerboundSetCommandMinecartPacket, ServerboundTestInstanceBlockActionPacket,
        TestInstanceAction, TestInstanceData, TestInstanceStatus, Vec3i,
    };
    let registry = RegistrySnapshot::load(registry::VANILLA_SNAPSHOT).unwrap();
    let pos = [41, 64, 40];
    let context = GameProtocolContext {
        has_infinite_materials: true,
        can_use_command_blocks: true,
    };
    let size = Vec3i { x: 2, y: 1, z: 3 };
    let status = Component::translatable("test_instance.description.no_test", vec![])
        .with_color(rustolia::chat::TextColor::named("red").unwrap());
    let cases = [
        (
            55,
            ServerboundGamePacket::SetCommandBlock(ServerboundSetCommandBlockPacket {
                pos,
                command: "say hello".into(),
                mode: CommandBlockMode::Redstone,
                flags: CommandBlockFlags {
                    track_output: true,
                    conditional: false,
                    automatic: false,
                },
            }),
        ),
        (
            56,
            ServerboundGamePacket::SetCommandMinecart(ServerboundSetCommandMinecartPacket {
                entity_id: 7,
                command: "say hello".into(),
                track_output: true,
            }),
        ),
        (
            65,
            ServerboundGamePacket::TestInstanceBlockAction(
                ServerboundTestInstanceBlockActionPacket {
                    pos,
                    action: TestInstanceAction::Query,
                    data: TestInstanceData {
                        test: None,
                        size: size.clone(),
                        rotation: Rotation::None,
                        ignore_entities: true,
                        status: TestInstanceStatus::Cleared,
                        error_message: None,
                    },
                },
            ),
        ),
    ];
    for (id, packet) in cases {
        assert_eq!(packet.id(), id);
        let body = packet.encode(context).unwrap();
        assert_eq!(
            ServerboundGamePacket::decode(id, &body, context, None).unwrap(),
            packet
        );
    }

    let block_entity = registry
        .block_entity_id("minecraft:test_instance_block")
        .unwrap();
    let update = ClientboundGamePacket::BlockEntityData(ClientboundBlockEntityDataPacket {
        pos,
        block_entity_type_id: block_entity,
        tag: nbt::snbt::compound(
            "{data:{size:[I;2,1,3],rotation:none,ignore_entities:1b,status:cleared}}",
        )
        .unwrap(),
    });
    let mut sender = Connection::new(Cursor::new(Vec::new()));
    sender.set_compression(8);
    sender.send_game(&update).unwrap();
    let responses = [None, Some(size)].map(|size| {
        ClientboundGamePacket::TestInstanceBlockStatus(ClientboundTestInstanceBlockStatus {
            status: status.clone(),
            size,
        })
    });
    for response in &responses {
        assert_eq!(response.id(), 129);
        sender.send_game(response).unwrap();
    }
    let mut receiver = Connection::new(Cursor::new(sender.into_inner().into_inner()));
    receiver.set_compression(8);
    assert_eq!(
        receiver
            .receive()
            .unwrap()
            .decode_clientbound_game()
            .unwrap(),
        update
    );
    for response in responses {
        assert_eq!(
            receiver
                .receive()
                .unwrap()
                .decode_clientbound_game()
                .unwrap(),
            response
        );
    }
}

#[test]
fn templates_heightmaps_and_gametests_use_native_chunk_states() {
    let mut states = [0; 4096];
    for column in states.as_chunks_mut::<16>().0 {
        column[0] = 1;
    }
    let mut chunk = ChunkData::from_noise(
        ChunkPos::new(-1, 0),
        -4,
        &states,
        &[false; 4096],
        &[[0; 64]],
        registry(),
    )
    .unwrap();
    let template = nbt::snbt::compound(
        r#"{size:[2,1,1],palette:[{Name:"minecraft:oak_planks"}],blocks:[{pos:[0,0,0],state:0},{pos:[1,0,0],state:0}],entities:[]}"#,
    ).unwrap();
    let before = chunk.to_nbt();
    assert!(
        chunk
            .place_block_template(registry(), &template, [-1, -61, 4], 0)
            .is_err()
    );
    assert_eq!(chunk.to_nbt(), before);
    chunk
        .place_block_template(registry(), &template, [-16, -61, 4], 0)
        .unwrap();
    let surface = chunk.world_surface(1).unwrap();
    assert_eq!(surface.first_available(0, 4), -60);
    assert_eq!(surface.first_available(1, 4), -60);
    assert_eq!(surface.first_available(2, 4), -63);

    let mut host = MemoryGameTestWorld::default();
    let dimension = "minecraft:overworld".parse().unwrap();
    let template_id: rustolia::gametest::TestId = "test:generated_column".parse().unwrap();
    host.levels.insert(dimension, Default::default());
    host.templates.insert(
        template_id.clone(),
        chunk.game_test_template([-16, -61, 4], [2, 1, 1]).unwrap(),
    );
    let mut environments = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environments);
    let body_id: rustolia::gametest::TestId = "test:check_planks".parse().unwrap();
    let body: TestFunction = Arc::new(|helper| {
        // Java GameTest relative positions include the test instance block's offset.
        helper.assert_block_present_in_structure(&"minecraft:oak_planks".parse().unwrap())?;
        helper.succeed();
        Ok(())
    });
    let functions = TestFunctionRegistry::from([(body_id.clone(), body)]);
    let data = TestData::new(
        EnvironmentHolder::Reference("minecraft:default".parse().unwrap()),
        template_id,
        10,
        0,
        true,
    );
    let instance = Arc::new(GameTestInstance::Function(FunctionGameTestInstance {
        data,
        function: body_id,
    }));
    let mut info = GameTestBatchFactory::direct("test:column".parse().unwrap(), instance);
    info.position = Some(GlobalPos {
        dimension: "minecraft:overworld".parse().unwrap(),
        pos: [0, 64, 0],
    });
    let mut runner = GameTestRunner::from_info(vec![info]).unwrap();
    runner.start(&mut host, &environments).unwrap();
    let mut ticker = GameTestTicker::default();
    for _ in 0..30 {
        if runner.is_stopped() {
            break;
        }
        ticker
            .tick(
                &mut runner,
                &mut host,
                &functions,
                &environments,
                &mut LogTestReporter,
            )
            .unwrap();
    }
    assert!(runner.is_stopped());
    assert!(runner.tracker.tests()[0].has_succeeded());
}

#[test]
fn block_steps_wire_updates_lighting_and_swim_nodes_respect_chunk_state() {
    let mut chunk = flat_chunk();
    let ore = [-15, -62, 4];
    chunk
        .set_block(
            ore[0],
            ore[1],
            ore[2],
            BlockState::new("minecraft:redstone_ore").with_property("lit", "false"),
        )
        .unwrap();
    assert!(
        !chunk
            .step_on_redstone_ore(ore, true, || panic!("careful step"), || false)
            .unwrap()
    );
    assert!(
        !chunk
            .step_on_redstone_ore(ore, false, || true, || false)
            .unwrap()
    );
    assert!(
        chunk
            .step_on_redstone_ore(ore, false, || true, || true)
            .unwrap()
    );
    assert_eq!(
        *chunk
            .block(ore[0], ore[1], ore[2])
            .unwrap()
            .property("lit")
            .unwrap(),
        "true"
    );

    let wire = [-14, -62, 4];
    chunk
        .set_block(-14, -62, 4, BlockState::new("minecraft:redstone_wire"))
        .unwrap();
    chunk
        .set_block(
            -13,
            -62,
            4,
            BlockState::new("minecraft:redstone_wire").with_property("power", "8"),
        )
        .unwrap();
    let neighbors = chunk
        .update_wire_power(registry(), wire, 2, |old, proposed| {
            assert_eq!((old, proposed), (0, 7));
            proposed
        })
        .unwrap();
    assert!(neighbors.contains(&[-13, -62, 4]));
    assert_eq!(
        *chunk.block(-14, -62, 4).unwrap().property("power").unwrap(),
        "7"
    );
    assert!(
        chunk
            .update_wire_power(registry(), wire, 2, |_, _| panic!("unchanged power"))
            .unwrap()
            .is_empty()
    );

    for x in [-16, -15] {
        chunk
            .set_block(x, -62, 5, BlockState::new("minecraft:water"))
            .unwrap();
    }
    let nodes = chunk.swim_neighbors([-16, -62, 5], &MobPathTypes::default(), true);
    assert!(
        nodes
            .iter()
            .any(|node| node.pos == [-15, -62, 5] && node.path_type == PathType::Water)
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.pos == [-16, -61, 5] && node.path_type == PathType::Breach)
    );
    assert!(nodes.iter().all(|node| node.pos[0] >= -16));

    rustolia::lighting::relight([&mut chunk], registry(), 1, true).unwrap();
    let block_light = chunk.simulation_light_layer(-4, LightLayer::Block).unwrap();
    assert_eq!(block_light.get(ore), 9);
    assert_eq!(block_light.get([-16, -62, 4]), 8);
    assert_eq!(
        chunk
            .simulation_light_layer(-4, LightLayer::Sky)
            .unwrap()
            .get([-16, -57, 8]),
        15
    );
}

#[test]
fn saved_block_ticks_are_unpacked_in_order_against_live_game_time() {
    let mut fields = flat_chunk().into_nbt();
    let list = nbt::snbt::compound(
        r#"{ticks:[{i:"minecraft:redstone_wire",x:-15,y:-62,z:4,t:3,p:-1},{i:"minecraft:oak_planks",x:-14,y:-60,z:4,t:1,p:0}]}"#,
    ).unwrap();
    fields.insert("block_ticks", list.get("ticks").unwrap().clone());
    let ticks = ChunkData::from_nbt(fields)
        .unwrap()
        .scheduled_block_ticks(100)
        .unwrap();
    assert_eq!(
        (
            ticks[0].trigger_tick,
            ticks[0].priority,
            ticks[0].sub_tick_order
        ),
        (103, TickPriority::High, 0)
    );
    assert_eq!(
        (
            ticks[1].trigger_tick,
            ticks[1].priority,
            ticks[1].sub_tick_order
        ),
        (101, TickPriority::Normal, 1)
    );
}

#[test]
fn mob_records_use_live_spawn_ai_variant_and_combat_defaults() {
    let uuid = 0x00000000_0000_4000_8000_000000000000_u128.to_be_bytes();
    let pose = EntityPose {
        pos: [-15.75, -62.25, 4.75],
        ..Default::default()
    };
    let chicken = EntityRecord::create_mob(EntityTypeIds::CHICKEN, uuid, pose, false).unwrap();
    let mut random = LegacyRandomSource::from_state(RandomState {
        seed: 0x4000_4000,
        gaussian: None,
    })
    .unwrap();
    assert_eq!(
        chicken.get("EggLayTime"),
        Some(&Tag::Int(6000 + random.next_bounded(6000)))
    );
    assert_eq!(
        chicken.get("variant"),
        Some(&Tag::String("minecraft:temperate".into()))
    );

    let phantom = EntityRecord::create_mob(EntityTypeIds::PHANTOM, uuid, pose, false).unwrap();
    assert_eq!(
        phantom.get("anchor_pos"),
        Some(&Tag::IntArray(vec![-16, -58, 4]))
    );
    let spider = EntityRecord::create_mob(EntityTypeIds::CAVE_SPIDER, uuid, pose, true).unwrap();
    assert_eq!(spider.get("Health"), Some(&Tag::Float(12f32.to_bits())));
    assert_eq!(EntityRecord::mob_attack_damage(&spider).unwrap(), 2.);
    assert!(EntityRecord::create_mob(EntityTypeIds::PLAYER, uuid, pose, false).is_err());
}

#[test]
fn generated_pack_loot_becomes_live_inventory_and_accepts_live_enchantments() {
    let output = tempfile::tempdir().unwrap();
    let mut generator = DataGenerator::cached(output.path(), "777", false);
    generator
        .vanilla_pack(true)
        .add_provider(VanillaGameplayData)
        .unwrap();
    generator.run().unwrap();
    assert!(
        output
            .path()
            .join("data/minecraft/worldgen/biome/plains.json")
            .is_file()
    );
    let definition = fs::read(
        output
            .path()
            .join("data/minecraft/loot_table/blocks/oak_planks.json"),
    )
    .unwrap();
    let table =
        LootTable::from_json(&serde_json::from_slice(&definition).unwrap(), registry()).unwrap();
    let world = LootHost(registry().block_state(1).unwrap().clone());
    let mut tables = LootRegistry::default();
    tables
        .tables
        .insert("minecraft:blocks/oak_planks".to_owned(), table);
    let tool = rustolia::player_data::Item::new("oak_planks", 1).unwrap();
    let params = LootParams::builder(&world, &tables)
        .with(rustolia::loot_tables::params::LootParam::Origin([0.; 3]))
        .with(rustolia::loot_tables::params::LootParam::BlockState(
            &world.0,
        ))
        .with(rustolia::loot_tables::params::LootParam::Tool(
            rustolia::predicates::item::ItemView {
                id: &tool.id,
                count: 1,
                components: tool.components(),
            },
        ))
        .build(LootContextParamSets::BLOCK)
        .unwrap();
    let mut items = generate_items(
        "minecraft:blocks/oak_planks",
        &params,
        registry(),
        &mut LegacyRandomSource::new(42),
    )
    .unwrap();
    assert_eq!(items.len(), 1);
    let item = &mut items[0];
    assert_eq!((&*item.id, item.count), ("minecraft:oak_planks", 1));
    item.set_enchantment("unbreaking", 255, registry()).unwrap();
    assert_eq!(item.enchantment("minecraft:unbreaking"), 255);
    assert!(item.set_enchantment("unknown", 1, registry()).is_err());
    item.set_enchantment("unbreaking", 0, registry()).unwrap();
    assert!(!item.has_components());
}

#[test]
fn named_loot_rejects_counts_the_live_inventory_cannot_store() {
    let world = LootHost(registry().block_state(1).unwrap().clone());
    let table = LootTable::from_json(
        &serde_json::json!({
            "type": "minecraft:empty",
            "pools": [{
                "rolls": 1,
                "entries": [{
                    "type": "minecraft:item",
                    "name": "minecraft:oak_planks",
                    "modifier": {"type": "minecraft:set_count", "count": 100}
                }]
            }]
        }),
        registry(),
    )
    .unwrap();
    let mut tables = LootRegistry::default();
    tables.tables.insert("test:overstacked".into(), table);
    let params = LootParams::builder(&world, &tables)
        .build(LootContextParamSets::EMPTY)
        .unwrap();
    let error = generate_items(
        "test:overstacked",
        &params,
        registry(),
        &mut LegacyRandomSource::new(42),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "loot count exceeds inventory limit");
}

fn flat_chunk() -> ChunkData {
    ChunkData::new_flat(
        ChunkPos::new(-1, 0),
        -4,
        1,
        &[(1, BlockState::new("minecraft:oak_planks"))],
        "minecraft:plains",
    )
    .unwrap()
}

struct LootHost(registry::BlockState);

impl LootWorld for LootHost {
    fn split_overstacked_loot(&self) -> bool {
        false
    }

    fn entity_context(&self, origin: Option<Position>) -> EntityContext<'_> {
        EntityContext {
            world: self,
            components: &EmptyContext,
            origin,
        }
    }
}

impl WorldView for LootHost {
    fn advancement_dimension(&self) -> &str {
        "minecraft:overworld"
    }
    fn is_loaded(&self, _: BlockPos) -> bool {
        true
    }
    fn block_state(&self, _: BlockPos) -> &registry::BlockState {
        &self.0
    }
    fn fluid_state(&self, _: BlockPos) -> &registry::BlockState {
        &self.0
    }
    fn block_entity(&self, _: BlockPos) -> Option<&dyn BlockEntityView> {
        None
    }
    fn biome(&self, _: BlockPos) -> &str {
        "minecraft:plains"
    }
    fn has_structure_piece(&self, _: BlockPos, _: &HolderSet) -> bool {
        false
    }
    fn is_smokey(&self, _: BlockPos) -> bool {
        false
    }
    fn raw_brightness(&self, _: BlockPos) -> i32 {
        15
    }
    fn can_see_sky(&self, _: BlockPos) -> bool {
        true
    }
    fn property_domain(
        &self,
        _: StateKind,
        _: &registry::BlockState,
        _: &str,
    ) -> Option<PropertyDomain<'_>> {
        None
    }
}

// Minimal version-7 registry snapshot for the public loader. The empty
// synchronization tables stand in for unrelated datapack registries.
fn registry() -> &'static RegistrySnapshot {
    static SNAPSHOT: OnceLock<RegistrySnapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        let blocks = [
            "minecraft:air",
            "minecraft:oak_planks",
            "minecraft:redstone_ore",
            "minecraft:redstone_wire",
            "minecraft:water",
        ];
        let biomes = ["minecraft:plains"];
        let types = ["minecraft:overworld"];
        let placeholders: Vec<_> = (0..30)
            .map(|index| format!("test:registry_{index}"))
            .collect();
        let mut tables: Vec<(&str, &[&str])> = vec![
            ("minecraft:block", &blocks),
            ("minecraft:item", &["minecraft:oak_planks"]),
            ("minecraft:fluid", &["minecraft:empty", "minecraft:water"]),
            ("minecraft:dimension", &types),
            ("minecraft:dimension_type", &types),
            ("minecraft:worldgen/biome", &biomes),
            ("minecraft:enchantment", &["minecraft:unbreaking"]),
        ];
        tables.extend(placeholders.iter().map(|name| (name.as_str(), &[][..])));

        fn number(bytes: &mut Vec<u8>, value: u32) {
            bytes.extend(value.to_be_bytes());
        }
        fn string(bytes: &mut Vec<u8>, value: &str) {
            bytes.extend((value.len() as u16).to_be_bytes());
            bytes.extend(value.as_bytes());
        }
        fn state(bytes: &mut Vec<u8>, name: &str, default: bool, properties: &[(&str, &str)]) {
            string(bytes, name);
            bytes.extend([u8::from(default), properties.len() as u8]);
            for &(key, value) in properties {
                string(bytes, key);
                string(bytes, value);
            }
        }
        fn packet(bytes: &mut Vec<u8>, id: u32, payload: &[u8]) {
            number(bytes, id);
            number(bytes, payload.len() as u32);
            bytes.extend(payload);
        }

        let mut bytes = b"RREG".to_vec();
        for entry in [7, 777, DATA_VERSION as u32, tables.len() as u32] {
            number(&mut bytes, entry);
        }
        for (name, entries) in tables {
            string(&mut bytes, name);
            number(&mut bytes, entries.len() as u32);
            for entry in entries {
                string(&mut bytes, entry);
            }
        }
        number(&mut bytes, 8);
        for index in [0, 1] {
            state(&mut bytes, blocks[index], true, &[]);
        }
        for (value, default) in [("false", true), ("true", false)] {
            state(&mut bytes, blocks[2], default, &[("lit", value)]);
        }
        for (power, default) in [("0", true), ("7", false), ("8", false)] {
            state(&mut bytes, blocks[3], default, &[("power", power)]);
        }
        state(&mut bytes, blocks[4], true, &[]);
        number(&mut bytes, 2);
        state(&mut bytes, "minecraft:empty", true, &[]);
        state(&mut bytes, "minecraft:water", true, &[]);

        number(&mut bytes, 1); // collision shapes
        number(&mut bytes, 0); // empty shape
        number(&mut bytes, 1); // light occlusion shapes
        bytes.push(0);
        number(&mut bytes, 8);
        for index in 0..8 {
            let solid = matches!(index, 1..=3);
            let flags = if solid {
                (1 << 2) | (1 << 3) | (1 << 10) | (1 << 14) | (1 << 17)
            } else {
                match index {
                    0 => (1 << 4) | 1,
                    7 => 1 << 1,
                    _ => 0,
                }
            };
            number(&mut bytes, flags);
            number(&mut bytes, u32::from(index == 7));
            bytes.extend([if index == 3 { 9 } else { 0 }, if solid { 15 } else { 0 }]);
            number(&mut bytes, 0);
            bytes.extend([0; 12]); // face shape indices
            bytes.extend([if solid { 63 } else { 0 }; 3]);
            for factor in [0.6f32, 1., 1., 1.] {
                number(&mut bytes, factor.to_bits());
            }
        }
        number(&mut bytes, 1);
        number(&mut bytes, 1); // oak planks item placement state
        bytes.push(64);
        number(&mut bytes, 0);
        bytes.extend([1, 255]); // enabled, no equipment slot
        number(&mut bytes, u32::MAX);
        bytes.extend([0, 0]); // no crafting remainder or mining tool
        number(&mut bytes, 35);
        packet(&mut bytes, 13, b"\x01\x11minecraft:vanilla");
        packet(&mut bytes, 15, &[0]);
        let named = [
            ("minecraft:dimension_type", &types[..]),
            ("minecraft:worldgen/biome", &biomes[..]),
        ];
        for (name, entries) in named
            .into_iter()
            .chain(placeholders.iter().map(|name| (name.as_str(), &[][..])))
        {
            let mut payload = Vec::new();
            let mut writer = PacketWriter::new(&mut payload);
            writer.write_utf(name, 128).unwrap();
            writer.write_var_i32(entries.len() as i32);
            for entry in entries {
                writer.write_utf(entry, 128).unwrap();
                writer.write_bool(true);
                writer.write_bytes(&[10, 0]); // empty network NBT compound
            }
            packet(&mut bytes, 7, &payload);
        }
        packet(
            &mut bytes,
            14,
            b"\x02\x0fminecraft:block\x00\x0eminecraft:item\x00",
        );
        let mut crc = flate2::Crc::new();
        crc.update(&bytes);
        number(&mut bytes, crc.sum());
        RegistrySnapshot::from_bytes(&bytes).unwrap()
    })
}
