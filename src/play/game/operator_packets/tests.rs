use super::super::*;
use crate::nbt::Tag;
use crate::protocol::{pack_position, put_string};
use crate::protocol_game::{
    ClientboundGamePacket, Component, Identifier, Mirror, Rotation,
    ServerboundJigsawGeneratePacket, ServerboundSetJigsawBlockPacket,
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
    world.time = Some(time.clone());
    let mut roster = Roster::default();
    let operators = Arc::new(Operators::empty(2));
    roster.operators = Some(operators.clone());
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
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
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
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
    let cart_pos = [40.5, 65., 40.5];
    let summon = crate::commands::CommandSet::all()
        .parse(
            r#"summon command_block_minecart ~ ~ ~ {Command:"say old",LastOutput:"previous"}"#,
            cart_pos,
            &registry,
        )
        .map_err(io::Error::other)?;
    let crate::commands::Command::Summon { entity, pos } = summon else {
        panic!("expected summon");
    };
    let cart = world.summon_command(&session.view, &entity, pos)?;
    let mut minecart = Vec::new();
    crate::protocol::put_varint(&mut minecart, cart as usize);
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
    assert_eq!(player.debug_subscriptions.len(), 1);
    assert!(player.debug_tracking.is_none());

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
    player.pose.pos = cart_pos;
    player.handle(command_block, &mut session)?;
    player.handle(command_minecart, &mut session)?;
    assert!(fields(&session.view, COMMAND, "minecraft:command_block").is_none());
    assert_eq!(
        *session.view.block(COMMAND).unwrap().name(),
        "minecraft:command_block"
    );
    let boats = world.boat_snapshot(ChunkPos::new(2, 2));
    let cart = boats
        .iter()
        .find(|boat| boat.id == cart)
        .unwrap()
        .command_metadata();
    assert_eq!(cart.command.as_deref(), Some("say old"));
    assert!(cart.output.is_some());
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

#[test]
fn operator_jigsaw_generate_packet_decodes_id_27() -> io::Result<()> {
    let action = ServerboundJigsawGeneratePacket {
        pos: [-19, 65, 23],
        levels: 20,
        keep_jigsaws: true,
    };
    let packet = typed_packet(27, &action)?;
    assert!(matches!(
        super::Action::decode(packet.id, &packet.payload)?,
        Some(super::Action::Generate(decoded)) if decoded == action
    ));
    for end in 0..packet.payload.len() {
        assert!(super::Action::decode(27, &packet.payload[..end]).is_err());
    }
    Ok(())
}

const JIGSAW: &str = "minecraft:jigsaw";
const START: [i32; 3] = [40, 66, 40];
const INLET: [i32; 3] = [41, 66, 40];
const OUTLET: [i32; 3] = [42, 66, 40];
const END: [i32; 3] = [43, 66, 40];

fn integers(values: [i32; 3]) -> Tag {
    Tag::List(values.map(Tag::Int).into())
}

fn doubles(values: [f64; 3]) -> Tag {
    Tag::List(values.map(|value| Tag::Double(value.to_bits())).into())
}

fn open_jigsaw(world: &World, view: &View, pos: [i32; 3], pool: &str) -> io::Result<()> {
    world.edit(
        view,
        pos,
        Some(BlockState::new(JIGSAW).with_property("orientation", "east_up")),
    )?;
    world.edit_operator_block(
        view,
        crate::chunk::operator::Edit::Jigsaw(ServerboundSetJigsawBlockPacket {
            pos,
            name: "fixture:operator".parse()?,
            target: "fixture:inlet".parse()?,
            pool: pool.parse()?,
            final_state: "minecraft:air".into(),
            joint: crate::protocol_game::JigsawJoint::Aligned,
            selection_priority: 0,
            placement_priority: 0,
        }),
    )?;
    Ok(())
}

fn jigsaw_templates(root: &std::path::Path) -> io::Result<()> {
    let directory = root.join("generated/fixture/structures");
    std::fs::create_dir_all(&directory)?;
    let palette = ["north_up", "south_up"].map(|orientation| {
        Tag::Compound(
            [
                ("Name", Tag::String(JIGSAW.into())),
                (
                    "Properties",
                    Tag::Compound(
                        [("orientation", Tag::String(orientation.into()))]
                            .into_iter()
                            .collect(),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        )
    });
    // The sockets point north and south in the file. Attaching to an
    // east-facing starter forces a counterclockwise quarter-turn.
    let blocks = [
        (
            [0, 0, 0],
            0,
            "fixture:inlet",
            "minecraft:empty",
            "minecraft:gold_block",
        ),
        (
            [0, 0, 1],
            1,
            "fixture:outlet",
            "fixture:end",
            "minecraft:diamond_block",
        ),
    ];
    for (name, size, count) in [("start", [1, 1, 2], 2), ("end", [1, 1, 1], 1)] {
        let blocks = blocks[..count]
            .iter()
            .map(|&(pos, index, name, pool, final_state)| {
                let nbt = [
                    ("id", JIGSAW),
                    ("name", name),
                    ("pool", pool),
                    ("target", "fixture:inlet"),
                    ("joint", "aligned"),
                    ("final_state", final_state),
                ]
                .into_iter()
                .map(|(key, value)| (key, Tag::String(value.into())))
                .collect();
                Tag::Compound(
                    [
                        ("pos", integers(pos)),
                        ("state", Tag::Int(index)),
                        ("nbt", Tag::Compound(nbt)),
                    ]
                    .into_iter()
                    .collect(),
                )
            });
        let data = [
            ("size", integers(size)),
            ("palette", Tag::List(palette.to_vec())),
            ("blocks", Tag::List(blocks.collect())),
            ("entities", Tag::List(Vec::new())),
        ]
        .into_iter()
        .collect();
        std::fs::write(
            directory.join(format!("{name}.nbt")),
            crate::data_core::structures::write_nbt(&data)?,
        )?;
    }
    Ok(())
}

#[test]
fn operator_jigsaw_owner_generates_rotated_pieces_and_reopens_anvil() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    // Jigsaw staging resolves rotated block states against the chunk registry.
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let center = world.spawn().chunk();
    let (mut view, _) = world.watch(center)?;
    let (observer, _) = world.watch(center)?;
    jigsaw_templates(dir.path())?;
    open_jigsaw(&world, &view, START, "fixture:start")?;
    let remote = [START[0] + 16_384, START[1], START[2]];
    let (other, _) = world.watch(ChunkPos::new(remote[0] >> 4, remote[2] >> 4))?;
    assert_ne!(world.live.owner(center), world.live.owner(other.center));
    open_jigsaw(&world, &other, remote, "fixture:start")?;
    observer.changes()?.for_each(drop);

    let mut packet = ServerboundJigsawGeneratePacket {
        pos: remote,
        levels: 1,
        keep_jigsaws: true,
    };
    world.generate_jigsaw(&view, packet.clone())?;
    assert_eq!(
        *other
            .block([remote[0] + 1, remote[1], remote[2]])
            .unwrap()
            .name(),
        "minecraft:air"
    );
    // Keep the subscribed window but move the dispatch center to a
    // separate live region. The source is visible yet owned elsewhere.
    packet.pos = START;
    view.center = other.center;
    world.generate_jigsaw(&view, packet.clone())?;
    view.center = center;
    assert_eq!(*view.block(INLET).unwrap().name(), "minecraft:air");
    for levels in [i32::MIN, 0] {
        packet.levels = levels;
        world.generate_jigsaw(&view, packet.clone())?;
    }
    assert_eq!(*view.block(INLET).unwrap().name(), "minecraft:air");

    packet.levels = 1;
    world.generate_jigsaw(&view, packet.clone())?;
    for (pos, orientation) in [(INLET, "west_up"), (OUTLET, "east_up"), (END, "west_up")] {
        assert_eq!(
            view.block(pos)
                .unwrap()
                .property("orientation")
                .unwrap()
                .to_string_lossy(),
            orientation
        );
        assert!(fields(&view, pos, JIGSAW).is_some());
    }
    assert_eq!(observer.changes()?.count(), 3);

    packet.levels = i32::MAX;
    packet.keep_jigsaws = false;
    world.generate_jigsaw(&view, packet.clone())?;
    assert_eq!(*view.block(INLET).unwrap().name(), "minecraft:gold_block");
    assert_eq!(
        *view.block(OUTLET).unwrap().name(),
        "minecraft:diamond_block"
    );
    assert_eq!(*view.block(END).unwrap().name(), "minecraft:gold_block");
    for pos in [INLET, OUTLET, END] {
        assert!(fields(&view, pos, JIGSAW).is_none());
    }

    open_jigsaw(&world, &view, START, "fixture:../start")?;
    observer.changes()?.for_each(drop);
    world.generate_jigsaw(&view, packet.clone())?;
    packet.pos = INLET;
    world.generate_jigsaw(&view, packet.clone())?;
    packet.pos = [START[0], i32::MAX, START[2]];
    world.generate_jigsaw(&view, packet)?;
    assert_eq!(observer.changes()?.count(), 0);
    world.save_chunks()?;
    drop((view, observer, other));
    executor.shutdown().unwrap();
    drop(world);

    let (world, executor) = World::configured(dir.path(), &settings)?;
    let (view, _) = world.watch(center)?;
    assert_eq!(
        *view.block(OUTLET).unwrap().name(),
        "minecraft:diamond_block"
    );
    assert_eq!(*view.block(END).unwrap().name(), "minecraft:gold_block");
    assert!(fields(&view, END, JIGSAW).is_none());
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn operator_protocol_generation_and_structure_entity_round_trip() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let operators = Arc::new(Operators::empty(2));
    let mut roster = Roster::default();
    roster.operators = Some(operators.clone());
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        id: crate::protocol::Profile::offline("Editor")?.id,
        name: "Editor".into(),
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center)?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);

    jigsaw_templates(dir.path())?;
    open_jigsaw(&world, &session.view, START, "fixture:start")?;
    let request = ServerboundJigsawGeneratePacket {
        pos: START,
        levels: 1,
        keep_jigsaws: true,
    };
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.abilities.mode = GameMode::Creative;
    player.client_load.confirm();
    player.handle(typed_packet(27, &request)?, &mut session)?;
    assert_eq!(*session.view.block(INLET).unwrap().name(), "minecraft:air");
    operators.update("Editor", true, false, Some(profile.id))?;
    player.abilities.mode = GameMode::Survival;
    player.handle(typed_packet(27, &request)?, &mut session)?;
    player.abilities.mode = GameMode::Creative;
    player.waiting = true;
    player.handle(typed_packet(27, &request)?, &mut session)?;
    assert_eq!(*session.view.block(INLET).unwrap().name(), "minecraft:air");
    player.waiting = false;
    player.handle(typed_packet(27, &request)?, &mut session)?;
    assert!(fields(&session.view, END, JIGSAW).is_some());

    let pos = [44, 66, 44];
    let source = [45.25, 66., 44.25];
    let command = crate::commands::CommandSet::all()
        .parse(
            "summon minecraft:pig 45.25 66 44.25 {NoAI:1b,NoGravity:1b,Rotation:[30.0f,0.0f]}",
            source,
            &registry,
        )
        .map_err(io::Error::other)?;
    let crate::commands::Command::Summon { entity, pos: spawn } = command else {
        panic!("expected summon");
    };
    let id = world.summon_command(&session.view, &entity, spawn)?;
    world.edit(
        &session.view,
        pos,
        Some(BlockState::new("minecraft:structure_block")),
    )?;
    let mut structure = ServerboundSetStructureBlockPacket::decode(&edit_packet(60, pos).payload)?;
    structure.mode = StructureMode::Save;
    structure.update_type = StructureUpdateType::SaveArea;
    structure.size = [1, 1, 1];
    structure.offset = [1, 0, 0];
    structure.integrity = 1.;
    for (name, ignore) in [("with_entities", false), ("blocks_only", true)] {
        structure.flags.ignore_entities = ignore;
        structure.name = format!("fixture:{name}");
        player.handle(typed_packet(60, &structure)?, &mut session)?;
        let file = dir
            .path()
            .join(format!("generated/fixture/structures/{name}.nbt"));
        let mut saved = crate::data_core::structures::read_nbt(std::fs::File::open(&file)?)?;
        let Some(Tag::List(entities)) = saved.get_mut("entities") else {
            panic!("missing entities")
        };
        if ignore {
            assert!(entities.is_empty());
        } else {
            let [Tag::Compound(entry)] = entities.as_slice() else {
                panic!("expected one entity")
            };
            assert_eq!(entry.get("pos"), Some(&doubles([0.25, 0., 0.25])));
            assert_eq!(entry.get("blockPos"), Some(&integers([0; 3])));
            let Some(Tag::Compound(nbt)) = entry.get("nbt") else {
                panic!("missing entity NBT")
            };
            assert_eq!(nbt.get("id"), Some(&Tag::String("minecraft:pig".into())));
            assert_eq!(nbt.get("Pos"), Some(&doubles(source)));
            assert!(nbt.get("UUID").is_none());
            let mut unsupported = entry.clone();
            let Some(Tag::Compound(nbt)) = unsupported.get_mut("nbt") else {
                unreachable!()
            };
            nbt.insert("id", Tag::String("fixture:unsupported".into()));
            entities.push(Tag::Compound(unsupported));
            std::fs::write(file, crate::data_core::structures::write_nbt(&saved)?)?;
        }
    }

    structure.name = "fixture:with_entities".into();
    structure.mode = StructureMode::Load;
    structure.update_type = StructureUpdateType::LoadArea;
    structure.offset = [0, 0, 2];
    structure.mirror = Mirror::FrontBack;
    structure.rotation = Rotation::Clockwise90;
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    let pigs = || {
        world
            .mob_snapshot(center)
            .into_iter()
            .flat_map(|group| {
                group
                    .iter()
                    .filter(|mob| mob.kind == crate::mobs::Kind::Pig)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(pigs().len(), 1);

    structure.flags.ignore_entities = false;
    player.handle(typed_packet(60, &structure)?, &mut session)?;
    let pigs = pigs();
    assert_eq!(pigs.len(), 2);
    let original = pigs.iter().find(|mob| mob.id == id).unwrap();
    let copy = pigs.iter().find(|mob| mob.id != id).unwrap();
    assert_ne!(original.uuid, copy.uuid);
    assert_eq!(copy.pose.pos, [44.75, 66., 46.75]);
    assert_eq!(copy.pose.rotation, [60., 0.]);
    assert!(copy.no_ai && copy.no_gravity);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn command_edit_packets_are_disabled_before_permissions() -> io::Result<()> {
    let mut packet = vec![42];
    put_string(&mut packet, "say hello");
    packet.push(0);
    for (id, body, expected) in [
        (
            55,
            edit_packet(55, COMMAND).payload,
            "Command blocks are not enabled with region threading",
        ),
        (
            56,
            packet,
            "Command block minecarts are not enabled with region threading",
        ),
    ] {
        let Some(super::Action::DisabledEditor(message)) = super::Action::decode(id, &body)? else {
            panic!("expected disabled editor");
        };
        assert_eq!(message, expected);
        assert!(super::Action::decode(id, &body[..body.len() - 1]).is_err());
    }
    for mode in [GameMode::Survival, GameMode::Adventure, GameMode::Spectator] {
        assert!(!super::can_edit(mode, Some(4)));
    }
    assert!(!super::can_edit(GameMode::Creative, None));
    assert!(!super::can_edit(GameMode::Creative, Some(1)));
    assert!(super::can_edit(GameMode::Creative, Some(2)));
    Ok(())
}

#[test]
fn play_custom_click_dispatches_payloads_and_keeps_help_callback() -> io::Result<()> {
    use crate::paper_server_runtime::connection::{ClickCallbacks, ClickKind, Phase};
    use crate::paper_server_runtime::persistence::Tag as Payload;
    use crate::protocol::custom::ClickHandler;
    use std::sync::Mutex;

    let received = Arc::new(Mutex::new(Vec::new()));
    let events = received.clone();
    let mut callbacks = ClickCallbacks::default();
    callbacks.listen(move |phase, click| {
        assert_eq!(phase, Phase::Play);
        events.lock().unwrap().push(click.clone());
    });
    let (tx, rx) = mpsc::channel();
    callbacks.register(
        ClickKind::Adventure,
        [1, 2, 3, 4],
        Some(1),
        Duration::from_secs(30),
        move |phase, click| {
            tx.send((phase, click.connection)).unwrap();
        },
    );
    let handler = ClickHandler::new(&Arc::new(callbacks));
    let click = |name: &str, tag: &[u8]| {
        let mut body = Vec::new();
        put_string(&mut body, name);
        crate::protocol::put_varint(&mut body, tag.len());
        body.extend_from_slice(tag);
        super::play_click(&handler, &body)
    };
    assert!(click("canvas:help", &[0])?.is_some());
    assert!(click("canvas:help", &[1, 42])?.is_none());
    assert!(click("foo:action", &[8, 0, 2, b'o', b'k'])?.is_none());
    let tag = crate::nbt::write_network(&Tag::Compound(
        [("id", Tag::IntArray(vec![1, 2, 3, 4]))]
            .into_iter()
            .collect(),
    ))
    .unwrap();
    for _ in 0..2 {
        assert!(click("paper:click_callback", &tag)?.is_none());
    }
    assert!(click("foo:action", &[3, 0]).is_err());
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 5);
    assert!(received[0].payload.is_none());
    assert_eq!(received[1].payload, Some(Payload::Byte(42)));
    assert_eq!(received[2].key.as_str(), "foo:action");
    assert_eq!(received[2].payload, Some(Payload::String("ok".into())));
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [(Phase::Play, received[0].connection)]
    );
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn play_custom_click_packet_before_teleport_confirmation() -> io::Result<()> {
    use crate::paper_server_runtime::connection::Phase;
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut settings = PlaySettings::default();
    let (tx, rx) = mpsc::channel();
    Arc::get_mut(&mut settings.configuration_tasks.clicks)
        .unwrap()
        .listen(move |phase, click| {
            tx.send((phase, click.key.clone())).unwrap();
        });
    let (world, executor) = World::configured(dir.path(), &settings)?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        id: crate::protocol::Profile::offline("Viewer")?.id,
        name: "Viewer".into(),
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        waiting: true,
        ..Default::default()
    };
    player.handle(
        Packet {
            id: 68,
            payload: b"\x06demo:x\x01\x00".to_vec(),
        },
        &mut session,
    )?;
    let (phase, key) = rx.try_recv().unwrap();
    assert_eq!(phase, Phase::Play);
    assert_eq!(key.as_str(), "demo:x");
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn reconfiguration_acknowledgement_requires_one_pending_switch() -> io::Result<()> {
    use crate::paper_server_runtime::{connection::*, profile::PaperPlayerProfile};
    let mut runtime =
        crate::paper_server_runtime::connection::Connection::new(ConnectionHandle(10), None);
    let profile = PaperPlayerProfile::new(Some([7; 16]), Some("Alex".into())).unwrap();
    runtime.begin_configuration(profile, false).unwrap();
    runtime.enter_play().unwrap();
    let ack = Packet {
        id: 16,
        payload: Vec::new(),
    };
    assert!(super::acknowledge_configuration(&mut runtime, &ack).is_err());
    runtime.reenter_configuration().unwrap();
    assert_eq!(runtime.phase(), Phase::AwaitingConfigurationAcknowledgement);
    assert_eq!(runtime.enter_play(), Err(Error::InvalidPhase));
    assert!(
        super::acknowledge_configuration(
            &mut runtime,
            &Packet {
                id: 16,
                payload: vec![0]
            }
        )
        .is_err()
    );
    assert_eq!(runtime.phase(), Phase::AwaitingConfigurationAcknowledgement);
    super::acknowledge_configuration(&mut runtime, &ack)?;
    assert_eq!(runtime.phase(), Phase::Configuration);
    assert!(super::acknowledge_configuration(&mut runtime, &ack).is_err());
    runtime.enter_play().unwrap();
    assert_eq!(runtime.phase(), Phase::Play);
    Ok(())
}

#[test]
#[ignore = "requires the registry snapshot"]
fn debug_subscriptions_follow_tracking_permissions_and_region_events() -> io::Result<()> {
    use crate::protocol_game::{DebugSubscription as Sub, DebugValue};
    use std::io::Cursor;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let operators = Arc::new(Operators::empty(2));
    let mut roster = Roster::default();
    roster.operators = Some(operators.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.install_circuit(false, 10000, None);
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let events = world.debug_events().unwrap();
    let profile = Profile {
        id: [13; 16],
        name: "Viewer".into(),
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.revisions.insert(center, 0);
    let mut player = Player {
        pose: world.spawn(),
        waiting: false,
        ..Default::default()
    };
    player.confirm_pose(&world);
    player.client_load.confirm();
    session.refresh(&player)?;
    slot.set_mob_active(true);
    let mut mobs = mobs::Tracker::default();
    let players = tracking::Tracker::default();
    let request = || Packet {
        id: 23,
        payload: vec![6, 0, 1, 8, 11, 14, 15],
    };
    let mut offset = 0;
    let mut read = |session: &mut Session<'_>| -> io::Result<Vec<ClientboundGamePacket>> {
        let transport::Transport::Memory(output) = session.conn.stream() else {
            unreachable!()
        };
        let mut wire = Connection::new(Cursor::new(output.get_ref()[offset..].to_vec()));
        offset = output.get_ref().len();
        let mut packets = Vec::new();
        while wire.stream().position() < wire.stream().get_ref().len() as u64 {
            let packet = wire.receive()?;
            if (26..=30).contains(&packet.id) {
                packets.push(packet.decode_clientbound_game()?);
            }
        }
        Ok(packets)
    };
    player.handle(request(), &mut session)?;
    player.sync_debug(&mut session, &mobs, &players)?;
    assert!(read(&mut session)?.is_empty());
    assert!(!events.neighbors_enabled());
    operators.update("Viewer", true, false, Some(profile.id))?;
    let bee = world.summon(&session.view, "minecraft:bee", [42.5, 65., 40.5])?;
    mobs.sync(&mut session, &player)?;
    assert!(mobs.shown(bee));
    // A request made before promotion becomes effective without a resend.
    player.sync_debug(&mut session, &mobs, &players)?;
    let packets = read(&mut session)?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugEntityValue(p)
        if p.entity_id == bee && p.update.subscription == Sub::Bees))
    );
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugChunkValue(p)
        if p.chunk_pos == center && p.update.subscription == Sub::Raids))
    );
    assert!(events.neighbors_enabled() && events.games_enabled());
    let switch = BlockState::new("minecraft:lever")
        .with_property("face", "floor")
        .with_property("facing", "east")
        .with_property("powered", "false");
    world.edit(&session.view, COMMAND, Some(switch.clone()))?;
    world.use_switch(&session.view, COMMAND, &switch, slot.id, 0.)?;
    world.edit(
        &session.view,
        [41, 64, 40],
        Some(BlockState::new("minecraft:lectern")),
    )?;
    world.player_game_event(slot.id, player.pose.pos, "minecraft:step")?;
    events.neighbor([2000, 64, 40]);
    let advance = |player: &mut Player, session: &mut Session<'_>| -> io::Result<()> {
        let start = Instant::now();
        let tick = slot.tick();
        while slot.tick() == tick {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        player.sync_debug(session, &mobs, &players)
    };
    advance(&mut player, &mut session)?;
    let updates = read(&mut session)?;
    assert!(
        updates
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugSample(p)
        if p.sample.len() == 4 && p.sample[0] > 0))
    );
    assert!(
        updates
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugBlockValue(p)
        if p.block_pos == [41,64,40] && p.update.subscription == Sub::Pois))
    );
    assert!(
        updates
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugEvent(p)
        if matches!(p.event.value, DebugValue::NeighborUpdates(_))))
    );
    assert!(
        updates
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugEvent(p)
        if matches!(p.event.value, DebugValue::GameEvents(_))))
    );
    assert!(
        !updates
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugEvent(p)
        if p.event.value == DebugValue::NeighborUpdates([2000,64,40])))
    );
    let uuid = world
        .mob_snapshot(center)
        .iter()
        .flat_map(|group| group.iter())
        .find(|mob| mob.id == bee)
        .unwrap()
        .uuid;
    assert!(roster.entities().set_mob_visibility(slot.id, uuid, false));
    advance(&mut player, &mut session)?;
    assert!(
        !read(&mut session)?
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugEntityValue(_)))
    );
    assert!(roster.entities().set_mob_visibility(slot.id, uuid, true));
    advance(&mut player, &mut session)?;
    assert!(
        read(&mut session)?
            .iter()
            .any(|p| matches!(p,ClientboundGamePacket::DebugEntityValue(p) if p.entity_id == bee))
    );
    events.neighbor(COMMAND);
    session.revisions.clear();
    advance(&mut player, &mut session)?;
    assert!(
        read(&mut session)?
            .iter()
            .all(|p| matches!(p, ClientboundGamePacket::DebugSample(_)))
    );
    session.revisions.insert(center, 0);
    advance(&mut player, &mut session)?;
    assert!(
        read(&mut session)?
            .iter()
            .any(|p| matches!(p, ClientboundGamePacket::DebugChunkValue(_)))
    );
    operators.update("Viewer", false, false, Some(profile.id))?;
    events.neighbor(COMMAND);
    player.sync_debug(&mut session, &mobs, &players)?;
    assert!(read(&mut session)?.is_empty());
    assert!(!events.neighbors_enabled());
    operators.update("Viewer", true, false, Some(profile.id))?;
    player.sync_debug(&mut session, &mobs, &players)?;
    assert!(events.neighbors_enabled());
    player.handle(
        Packet {
            id: 23,
            payload: vec![0],
        },
        &mut session,
    )?;
    assert!(!events.neighbors_enabled() && !events.games_enabled());
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
