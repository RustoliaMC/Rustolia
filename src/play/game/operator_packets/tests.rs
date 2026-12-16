use super::super::*;
use crate::nbt::Tag;
use crate::protocol::{pack_position, put_string};
use crate::protocol_game::{
    ClientboundGamePacket, Component, Identifier, Mirror, Rotation,
    ServerboundSetStructureBlockPacket, ServerboundTestInstanceBlockActionPacket, StructureMode,
    StructureUpdateType, TestInstanceAction, TestInstanceData, TestInstanceStatus, Vec3i,
    WireCodec,
};

const COMMAND: [i32; 3] = [40, 64, 40];
const INSTANCE: [i32; 3] = [44, 64, 40];
const INSTANCE_KIND: &str = "minecraft:test_instance_block";
const BLOCKS: [(u32, [i32; 3], &str, &str, &str); 3] = [
    (
        59,
        [41, 64, 40],
        "minecraft:jigsaw",
        "name",
        "minecraft:editor",
    ),
    (
        60,
        [42, 64, 40],
        "minecraft:structure_block",
        "metadata",
        "marker",
    ),
    (
        61,
        [43, 64, 40],
        "minecraft:test_block",
        "message",
        "test message",
    ),
];

fn edit_packet(id: u32, pos: [i32; 3]) -> Packet {
    let mut payload = pack_position(pos).to_be_bytes().to_vec();
    match id {
        55 => {
            put_string(&mut payload, "say hello");
            payload.extend([0, 6]);
        }
        59 => {
            for value in ["editor", "target", "pool", "minecraft:air", "rollable"] {
                put_string(&mut payload, value);
            }
            payload.extend([1, 2]);
        }
        60 => {
            payload.extend([0, 2]);
            put_string(&mut payload, "structure");
            payload.extend([0; 8]);
            put_string(&mut payload, "marker");
            payload.extend(0.5_f32.to_be_bytes());
            payload.extend([0, 15]);
        }
        61 => {
            payload.push(3);
            put_string(&mut payload, "test message");
        }
        _ => unreachable!(),
    }
    Packet { id, payload }
}

fn fields(view: &View, pos: [i32; 3], kind: &str) -> Option<crate::nbt::Compound> {
    view.chunk(ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
        .unwrap()
        .find_block_entity_id(pos, kind)
        .unwrap()
        .map(|(_, fields)| fields.clone())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn operator_packet_owner_permissions_and_persistence() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let mut roster = Roster::default();
    let operators = Arc::new(Operators::empty(2));
    roster.operators = Some(operators.clone());
    let profile = Profile {
        id: crate::protocol::Profile::offline("Editor")?.id,
        name: "Editor".into(),
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center)?;
    let (observer, _) = world.watch(center)?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    for (_, pos, kind, _, _) in BLOCKS {
        world.edit(&session.view, pos, Some(BlockState::new(kind)))?;
    }
    world.edit(
        &session.view,
        COMMAND,
        Some(BlockState::new("minecraft:command_block")),
    )?;
    world.edit(
        &session.view,
        INSTANCE,
        Some(BlockState::new(INSTANCE_KIND)),
    )?;
    assert_eq!(observer.changes()?.count(), 5);
    let mut player = Player::default();
    player.waiting = false;
    player.client_load.confirm();

    let error = player
        .handle(
            Packet {
                id: 16,
                payload: vec![],
            },
            &mut session,
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Client acknowledged reconfiguration when not reconfiguring"
    );
    for id in [16, 23, 27, 45, 55, 56, 59, 60, 61, 65] {
        let error = player
            .handle(
                Packet {
                    id,
                    payload: vec![0xff],
                },
                &mut session,
            )
            .unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::PermissionDenied);
    }
    let command_block = edit_packet(55, COMMAND);
    let mut minecart = vec![42];
    put_string(&mut minecart, "say hello");
    minecart.push(1);
    let command_minecart = Packet {
        id: 56,
        payload: minecart,
    };
    player.handle(edit_packet(55, COMMAND), &mut session)?;
    player.handle(
        Packet {
            id: 56,
            payload: command_minecart.payload.clone(),
        },
        &mut session,
    )?;
    let mut instance = ServerboundTestInstanceBlockActionPacket {
        pos: INSTANCE,
        action: TestInstanceAction::Set,
        data: TestInstanceData {
            test: Some("fixture:unknown".parse()?),
            size: Vec3i { x: 2, y: 1, z: 1 },
            rotation: Rotation::Clockwise180,
            ignore_entities: true,
            status: TestInstanceStatus::Finished,
            error_message: Some(Component::literal("example failure")),
        },
    };
    player.abilities.mode = GameMode::Creative;
    player.handle(typed_packet(65, &instance)?, &mut session)?;
    assert!(fields(&session.view, INSTANCE, INSTANCE_KIND).is_none());
    for (id, pos, kind, _, _) in BLOCKS {
        player.handle(edit_packet(id, pos), &mut session)?;
        assert!(fields(&session.view, pos, kind).is_none());
    }
    player.handle(
        Packet {
            id: 23,
            payload: vec![1, 0],
        },
        &mut session,
    )?;
    assert!(player.debug_subscriptions.is_empty());

    operators.update("Editor", true, false, Some(profile.id))?;
    player.handle(
        Packet {
            id: 23,
            payload: vec![1, 0],
        },
        &mut session,
    )?;
    assert_eq!(player.debug_subscriptions.len(), 1);
    player.abilities.mode = GameMode::Survival;
    for (id, pos, kind, _, _) in BLOCKS {
        player.handle(edit_packet(id, pos), &mut session)?;
        assert!(fields(&session.view, pos, kind).is_none());
    }

    player.abilities.mode = GameMode::Creative;
    player.waiting = true;
    for (id, pos, kind, _, _) in BLOCKS {
        player.handle(edit_packet(id, pos), &mut session)?;
        assert!(fields(&session.view, pos, kind).is_none());
    }
    player.waiting = false;
    player.handle(command_block, &mut session)?;
    player.handle(command_minecart, &mut session)?;
    assert!(fields(&session.view, COMMAND, "minecraft:command_block").is_none());
    assert_eq!(
        *session.view.block(COMMAND).unwrap().name(),
        "minecraft:command_block"
    );
    assert_eq!(observer.changes()?.count(), 0);
    for (id, pos, kind, key, value) in BLOCKS {
        player.handle(edit_packet(id, pos), &mut session)?;
        assert_eq!(
            fields(&session.view, pos, kind).unwrap().get(key),
            Some(&Tag::String(value.into()))
        );
    }
    let changes: Vec<_> = observer.changes()?.collect();
    assert_eq!(changes.len(), BLOCKS.len());
    assert!(
        changes
            .windows(2)
            .all(|pair| pair[0].revision < pair[1].revision)
    );
    for ((_, pos, kind, key, value), change) in BLOCKS.into_iter().zip(changes) {
        assert_eq!(change.pos, pos);
        let (actual_kind, Tag::Compound(tag)) = change.entity_tag.as_deref().unwrap() else {
            panic!("missing block entity tag for {kind}");
        };
        assert_eq!(*actual_kind, kind);
        assert_eq!(tag.get(key), Some(&Tag::String(value.into())));
        assert!(tag.get("id").is_none());
    }
    assert_eq!(
        session
            .view
            .block(BLOCKS[1].1)
            .unwrap()
            .property("mode")
            .unwrap()
            .to_string_lossy(),
        "corner"
    );
    assert_eq!(
        session
            .view
            .block(BLOCKS[2].1)
            .unwrap()
            .property("mode")
            .unwrap()
            .to_string_lossy(),
        "accept"
    );

    for action in [TestInstanceAction::Init, TestInstanceAction::Query] {
        instance.action = action;
        player.handle(typed_packet(65, &instance)?, &mut session)?;
    }
    assert!(fields(&session.view, INSTANCE, INSTANCE_KIND).is_none());
    for action in [
        TestInstanceAction::Set,
        TestInstanceAction::Reset,
        TestInstanceAction::Save,
        TestInstanceAction::Export,
        TestInstanceAction::Run,
    ] {
        instance.action = action;
        player.handle(typed_packet(65, &instance)?, &mut session)?;
        let change = observer.changes()?.next().unwrap();
        let entity = fields(&session.view, INSTANCE, INSTANCE_KIND).unwrap();
        let Some(Tag::Compound(data)) = entity.get("data") else {
            panic!("missing test instance data");
        };
        assert_eq!(
            change.entity_tag.as_deref().unwrap().1,
            Tag::Compound(
                [("data", Tag::Compound(data.clone()))]
                    .into_iter()
                    .collect()
            )
        );
        assert_eq!(
            data.get("test"),
            Some(&Tag::String("fixture:unknown".into()))
        );
        assert_eq!(data.get("size"), Some(&Tag::IntArray(vec![2, 1, 1])));
        assert_eq!(data.get("rotation"), Some(&Tag::String("180".into())));
        assert_eq!(data.get("ignore_entities"), Some(&Tag::Byte(1)));
        let (status, error) = if action == TestInstanceAction::Reset {
            ("cleared", None)
        } else {
            ("finished", Some(Tag::String("example failure".into())))
        };
        assert_eq!(data.get("status"), Some(&Tag::String(status.into())));
        assert_eq!(data.get("error_message"), error.as_ref());
    }
    let saved_instance = fields(&session.view, INSTANCE, INSTANCE_KIND).unwrap();

    let scanner = [45, 67, 43];
    let kind = "minecraft:structure_block";
    world.edit(&session.view, scanner, Some(BlockState::new(kind)))?;
    let mut packet = edit_packet(60, scanner);
    packet.payload[8] = 3; // Scan area.
    packet.payload[9] = 0; // Save mode.
    player.handle(packet, &mut session)?;
    let scanned = fields(&session.view, scanner, kind).unwrap();
    for key in ["posX", "posY", "posZ"] {
        assert_eq!(scanned.get(key), Some(&Tag::Int(-2)));
    }
    for key in ["sizeX", "sizeY", "sizeZ"] {
        assert_eq!(scanned.get(key), Some(&Tag::Int(2)));
    }

    let source = [47, 65, 40];
    let void = [48, 65, 40];
    let target = [42, 65, 39];
    let mirrored_target = [41, 65, 38];
    let untouched = [42, 65, 38];
    for (pos, state) in [
        (
            source,
            BlockState::new("minecraft:oak_log").with_property("axis", "x"),
        ),
        (void, BlockState::new("minecraft:structure_void")),
        ([48, 65, 41], BlockState::new("minecraft:quartz_block")),
        (untouched, BlockState::new("minecraft:diamond_block")),
    ] {
        world.edit(&session.view, pos, Some(state))?;
    }
    let mut structure =
        ServerboundSetStructureBlockPacket::decode(&edit_packet(60, BLOCKS[1].1).payload)?;
    structure.update_type = StructureUpdateType::SaveArea;
    structure.mode = StructureMode::Save;
    structure.offset = [5, 1, 0];
    structure.size = [2, 1, 2];
    structure.integrity = 1.0;
    structure.name = "minecraft:empty".into();
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    let template = dir.path().join("generated/minecraft/structures/empty.nbt");
    let saved = crate::data_core::structures::read_nbt(std::fs::File::open(&template)?)?;
    assert_eq!(saved.get("DataVersion"), Some(&Tag::Int(5023)));
    assert_eq!(
        saved.get("size"),
        Some(&Tag::List(vec![Tag::Int(2), Tag::Int(1), Tag::Int(2)]))
    );
    assert!(matches!(saved.get("blocks"), Some(Tag::List(blocks)) if blocks.len() == 3));
    assert_eq!(saved.get("entities"), Some(&Tag::List(vec![])));

    instance.action = TestInstanceAction::Query;
    instance.data.test = Some("minecraft:always_pass".parse::<Identifier>()?);
    player.handle(typed_packet(65, &instance)?, &mut session)?;
    instance.action = TestInstanceAction::Init;
    player.handle(typed_packet(65, &instance)?, &mut session)?;

    structure.offset = [0, 1, -1];
    structure.update_type = StructureUpdateType::LoadArea;
    structure.mode = StructureMode::Load;
    structure.mirror = Mirror::FrontBack;
    structure.rotation = Rotation::Clockwise90;
    structure.size = [0; 3];
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    assert_ne!(
        *session.view.block(target).unwrap().name(),
        "minecraft:oak_log"
    );
    assert_eq!(
        fields(&session.view, structure.pos, kind)
            .unwrap()
            .get("sizeX"),
        Some(&Tag::Int(2))
    );
    observer.changes()?.for_each(drop);

    structure.size = [2, 1, 2];
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    let log = session.view.block(target).unwrap();
    assert_eq!(*log.name(), "minecraft:oak_log");
    assert_eq!(log.property("axis").unwrap().to_string_lossy(), "z");
    assert_eq!(
        *session.view.block(untouched).unwrap().name(),
        "minecraft:diamond_block"
    );
    assert_eq!(
        *session.view.block(mirrored_target).unwrap().name(),
        "minecraft:quartz_block"
    );
    let updates: Vec<_> = observer
        .changes()?
        .filter(|change| [target, mirrored_target].contains(&change.pos))
        .collect();
    assert_eq!(updates.len(), 2);
    assert!(updates[0].revision < updates[1].revision);

    structure.name = "fixture:missing".into();
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    structure.update_type = StructureUpdateType::SaveArea;
    structure.mode = StructureMode::Save;
    structure.offset = [48, 0, 0];
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    structure.name = "minecraft:../escape".into();
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    assert!(!dir.path().join("generated/minecraft/escape.nbt").exists());
    player.handle(edit_packet(60, BLOCKS[1].1), &mut session)?;

    world.save_chunks()?;
    drop(session);
    let transport::Transport::Memory(data) = conn.into_inner() else {
        unreachable!()
    };
    let len = data.get_ref().len() as u64;
    let mut receiver = Connection::new(std::io::Cursor::new(data.into_inner()));
    let expected_messages = [
        "Command blocks are not enabled with region threading",
        "Command block minecarts are not enabled with region threading",
        "Command blocks are not enabled with region threading",
        "Command block minecarts are not enabled with region threading",
        "structure_block.size_success",
        "structure_block.save_success",
        "structure_block.load_prepare",
        "structure_block.load_success",
        "structure_block.load_not_found",
        "structure_block.save_failure",
        "structure_block.invalid_structure_name",
    ];
    let mut messages = Vec::new();
    let mut statuses = Vec::new();
    // The in-memory writer contains only the replies generated by these actions.
    while messages.len() < expected_messages.len() || statuses.len() < 4 {
        let packet = receiver.receive()?;
        match packet.id {
            124 => {
                let tag = crate::nbt::read_network(
                    &packet.payload[..packet.payload.len() - 1],
                    crate::nbt::Limits::default(),
                )
                .map_err(io::Error::other)?;
                let key = match &tag {
                    Tag::String(key) => key,
                    Tag::Compound(fields) => {
                        let Some(Tag::String(key)) = fields.get("translate") else {
                            panic!("missing translation key")
                        };
                        key
                    }
                    _ => panic!("unexpected reply"),
                };
                messages.push(key.to_string_lossy());
            }
            129 => {
                let ClientboundGamePacket::TestInstanceBlockStatus(status) =
                    packet.decode_clientbound_game()?
                else {
                    panic!("wrong status packet");
                };
                statuses.push(status);
            }
            _ => panic!("unexpected reply ID {}", packet.id),
        }
    }
    assert_eq!(receiver.into_inner().position(), len);
    assert_eq!(messages, expected_messages);
    for status in &statuses[..2] {
        assert_eq!(
            status.status,
            Component::translatable("test_instance.description.no_test", vec![])
                .with_color(crate::chat::TextColor::named("red").unwrap())
        );
        assert!(status.size.is_none());
    }
    assert_eq!(statuses[2].size, Some(Vec3i { x: 2, y: 1, z: 2 }));
    assert!(statuses[3].size.is_none());
    assert_eq!(statuses[2].status, statuses[3].status);
    drop(observer);
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::configured(dir.path(), &settings)?;
    let (view, _) = world.watch(center)?;
    for (_, pos, kind, key, value) in BLOCKS {
        assert_eq!(
            fields(&view, pos, kind).unwrap().get(key),
            Some(&Tag::String(value.into()))
        );
    }
    assert_eq!(fields(&view, INSTANCE, INSTANCE_KIND), Some(saved_instance));
    assert_eq!(*view.block(target).unwrap().name(), "minecraft:oak_log");
    executor.shutdown().unwrap();
    Ok(())
}

fn typed_packet(id: u32, packet: &impl WireCodec) -> io::Result<Packet> {
    Ok(Packet {
        id,
        payload: packet.encode()?,
    })
}
