use super::super::*;
use crate::nbt::Tag;
use crate::protocol::{pack_position, put_string};

const BLOCKS: [(u32, [i32; 3], &str, &str, &str); 4] = [
    (
        55,
        [40, 64, 40],
        "minecraft:command_block",
        "Command",
        "say hello",
    ),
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
    assert_eq!(observer.changes()?.count(), 4);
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
    player.abilities.mode = GameMode::Creative;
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
    for ((id, pos, kind, key, value), change) in BLOCKS.into_iter().zip(changes) {
        assert_eq!(change.pos, pos);
        if id == 55 {
            assert!(change.entity_tag.is_none());
        } else {
            let (actual_kind, Tag::Compound(tag)) = change.entity_tag.as_deref().unwrap() else {
                panic!("missing block entity tag for {kind}");
            };
            assert_eq!(*actual_kind, kind);
            assert_eq!(tag.get(key), Some(&Tag::String(value.into())));
            assert!(tag.get("id").is_none());
        }
    }
    let command = session.view.block(BLOCKS[0].1).unwrap();
    assert_eq!(*command.name(), "minecraft:chain_command_block");
    assert_eq!(
        command.property("conditional").unwrap().to_string_lossy(),
        "true"
    );
    assert_eq!(
        session
            .view
            .block(BLOCKS[2].1)
            .unwrap()
            .property("mode")
            .unwrap()
            .to_string_lossy(),
        "corner"
    );
    assert_eq!(
        session
            .view
            .block(BLOCKS[3].1)
            .unwrap()
            .property("mode")
            .unwrap()
            .to_string_lossy(),
        "accept"
    );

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

    world.save_chunks()?;
    drop(session);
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
    executor.shutdown().unwrap();
    Ok(())
}
