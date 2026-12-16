use std::{collections::BTreeSet, io::ErrorKind};

use super::*;

const GAME_MASTER: GameProtocolContext = GameProtocolContext {
    has_infinite_materials: true,
    can_use_command_blocks: true,
};

fn bytes(hex: &str) -> Vec<u8> {
    hex.split_ascii_whitespace()
        .map(|value| u8::from_str_radix(value, 16).unwrap())
        .collect()
}

macro_rules! packet_fixtures {
    (clientbound; $($test:ident @ $id:literal = $body:literal;)+) => {
        mod clientbound_packets {
            use super::*;
            pub(super) const IDS: &[i32] = &[$($id),+];

            $(
                #[test]
                fn $test() {
                    let body = bytes($body);
                    let packet = ClientboundGamePacket::decode($id, &body).unwrap();
                    assert_eq!(packet.id(), $id);
                    let location = match stringify!($test) {
                        "debug_block_value" => "minecraft:debug/block_value",
                        "debug_chunk_value" => "minecraft:debug/chunk_value",
                        "debug_entity_value" => "minecraft:debug/entity_value",
                        "debug_event" => "minecraft:debug/event",
                        other => return check_clientbound(packet, body, $id, &format!("minecraft:{other}")),
                    };
                    check_clientbound(packet, body, $id, location);

                }
            )+
        }
    };
    (serverbound; $($test:ident @ $id:literal = $body:literal;)+) => {
        mod serverbound_packets {
            use super::*;
            pub(super) const IDS: &[i32] = &[$($id),+];

            $(
                #[test]
                fn $test() {
                    let body = bytes($body);
                    let packet = ServerboundGamePacket::decode($id, &body, GAME_MASTER, None).unwrap();
                    assert_eq!(packet.id(), $id);
                    assert_eq!(packet.packet_type().location, concat!("minecraft:", stringify!($test)));
                    assert_eq!(packet.encode(GAME_MASTER).unwrap(), body);
                    for len in 0..body.len() {
                        assert!(ServerboundGamePacket::decode($id, &body[..len], GAME_MASTER, None).is_err(), "prefix length {len}");
                    }
                    let mut trailing = body;
                    trailing.push(0);
                    assert!(ServerboundGamePacket::decode($id, &trailing, GAME_MASTER, None).is_err());
                }
            )+
        }
    };
}

fn check_clientbound(packet: ClientboundGamePacket, body: Vec<u8>, id: i32, location: &str) {
    assert_eq!(packet.packet_type().location, location);
    assert_eq!(packet.encode().unwrap(), body);
    for len in 0..body.len() {
        assert!(
            ClientboundGamePacket::decode(id, &body[..len]).is_err(),
            "prefix length {len}"
        );
    }
    let mut trailing = body;
    trailing.push(0);
    assert!(ClientboundGamePacket::decode(id, &trailing).is_err());
}

packet_fixtures! {
    clientbound;
    animate @ 2 = "de 02 02";
    award_stats @ 3 = "02 03 96 01 fb ff ff ff 0f 07 05 64";
    block_changed_ack @ 4 = "d2 09";
    block_destruction @ 5 = "7d 00 00 00 c0 00 00 6f f7 ff";
    block_entity_data @ 6 = "00 00 00 c0 00 00 6f f7 02 0a 01 00 01 78 04 00";
    block_event @ 7 = "00 00 00 c0 00 00 6f f7 ff b4 b4 03";
    block_update @ 8 = "00 00 00 c0 00 00 6f f7 ac 02";
    command_suggestions @ 15 = "cb 01 07 06 02 03 6f 6e 65 01 08 00 07 74 6f 6f 6c 74 69 70 03 74 77 6f 00";
    custom_chat_completions @ 23 = "02 02 05 66 69 72 73 74 03 e4 ba 8c";
    debug_block_value @ 26 = "00 00 00 c0 00 00 6f f7 0e 01 00 00 00 00 00 00 00 00";
    debug_chunk_value @ 27 = "00 00 00 03 ff ff ff fe 0a 01";
    debug_entity_value @ 28 = "d9 02 01 00";
    debug_event @ 29 = "0e 00 00 00 c0 00 00 6f f7";
    debug_sample @ 30 = "02 00 00 00 00 49 96 02 d2 ff ff ff ff ff ff ff ef 00";
    delete_chat @ 31 = "81 01";
    entity_event @ 34 = "ff ff ff 35 f3";
    add_transient_block @ 37 = "00 00 00 c0 00 00 6f f7 b3 03";
    game_rule_values @ 40 = "01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 05 66 61 6c 73 65";
    game_test_highlight_pos @ 41 = "00 00 00 c0 00 00 6f f7 00 00 00 00 00 00 00 00";
    hurt_animation @ 43 = "96 01 c2 35 00 00";
    low_disk_space_warning @ 51 = "";
    map_item_data @ 52 = "9b 02 03 01 01 01 0a fb 10 0c 01 08 00 03 70 69 6e 02 01 7e 7f 02 4d 58";
    move_entity_pos @ 54 = "80 01 01 ff ff 00 4b 6d 60";
    move_entity_pos_rot @ 55 = "81 01 05 02 ff d8 00 05 00 09 86 01 00 00 ff ee 00 15 80 20";
    move_minecart_along_track @ 56 = "84 01 01 3f f4 00 00 00 00 00 00 40 04 00 00 00 00 00 00 c0 0c 00 00 00 00 00 00 bf d0 00 00 00 00 00 00 3f a0 00 00 00 00 00 00 3f c0 00 00 00 00 00 00 20 f0 3f 40 00 00";
    move_entity_rot @ 57 = "84 01 01 20 80";
    open_book @ 59 = "01";
    open_sign_editor @ 61 = "00 00 00 c0 00 00 6f f7 00";
    player_look_at @ 72 = "01 3f d0 00 00 00 00 00 00 40 16 00 00 00 00 00 00 c0 1f 00 00 00 00 00 00 01 9d 01 01";
    rotate_head @ 85 = "a3 01 80";
    section_blocks_update @ 86 = "ff ff ff ff ff d0 00 02 02 bc 95 4b a3 82 f4 03";
    select_advancements_tab @ 87 = "01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74";
    server_data @ 88 = "08 00 06 43 61 6e 76 61 73 01 03 ab cd ef";
    set_held_slot @ 107 = "05";
    set_player_inventory @ 110 = "2a 02 b3 01 02 01 01 3c 03 11 13";
    set_simulation_distance @ 113 = "10";
    start_configuration @ 120 = "";
    swing_animation @ 123 = "98 01 01 02 1a";
    test_instance_block_status @ 129 = "08 00 07 72 75 6e 6e 69 6e 67 01 0a 09 08";
    ticking_state @ 130 = "42 22 00 00 01";
    ticking_step @ 131 = "ac 02";
    update_advancements @ 133 = "01 01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 01 10 6d 69 6e 65 63 72 61 66 74 3a 70 61 72 65 6e 74 01 08 00 05 74 69 74 6c 65 08 00 07 64 65 74 61 69 6c 73 b3 01 01 00 00 02 00 00 00 07 0c 6d 69 6e 65 63 72 61 66 74 3a 62 67 01 02 01 61 01 62 01 40 60 00 00 40 a0 00 00 01 11 6d 69 6e 65 63 72 61 66 74 3a 72 65 6d 6f 76 65 64 01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 02 01 61 01 00 00 01 8c 19 7b 6a d2 01 62 00 01";
    projectile_power @ 138 = "87 01 3f c0 00 00 00 00 00 00";
    waypoint @ 141 = "02 01 00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 11 6d 69 6e 65 63 72 61 66 74 3a 64 65 66 61 75 6c 74 01 28 32 3c 01 0c c4 ff ff ff 0f 1e";
}
packet_fixtures! {
    serverbound;
    accept_teleportation @ 0 = "d5 01 3f f4 00 00 00 00 00 00 40 04 00 00 00 00 00 00 c0 0a 00 00 00 00 00 00 42 36 00 00 c2 b4 00 00";
    attack @ 1 = "bb 02";
    bundle_item_selected @ 3 = "07 ff ff ff ff 0f";
    change_game_mode @ 5 = "03";
    chunk_batch_received @ 11 = "41 18 00 00";
    client_tick_end @ 13 = "";
    command_suggestion @ 15 = "89 01 0e 2f 74 65 73 74 20 61 72 67 75 6d 65 6e 74";
    configuration_acknowledged @ 16 = "";
    debug_subscription_request @ 23 = "03 00 0a 0e";
    jigsaw_generate @ 27 = "00 00 00 c0 00 00 6f f7 06 01";
    move_player_pos @ 30 = "3f f8 00 00 00 00 00 00 40 04 00 00 00 00 00 00 c0 14 00 00 00 00 00 00 03";
    move_player_pos_rot @ 31 = "3f f0 00 00 00 00 00 00 c0 14 00 00 00 00 00 00 40 00 00 00 00 00 00 00 43 35 00 00 42 b6 00 00 02";
    move_player_rot @ 32 = "c2 06 00 00 44 34 00 00 01";
    move_player_status_only @ 33 = "03";
    player_abilities @ 40 = "02";
    player_action @ 41 = "08 00 00 00 c0 00 00 6f f7 05 b1 01";
    player_loaded @ 44 = "";
    punch @ 46 = "";
    rename_item @ 49 = "08 54 65 73 74 20 e5 90 8d";
    seen_advancements @ 51 = "00 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74";
    set_command_block @ 55 = "00 00 00 c0 00 00 6f f7 0c 73 61 79 20 67 72 65 65 74 69 6e 67 02 07";
    set_command_minecart @ 56 = "91 01 0c 73 61 79 20 6d 69 6e 65 63 61 72 74 01";
    set_creative_mode_slot @ 57 = "ff ff 01 b3 01 02 01 01 01 3c 03 01 11 13";
    set_game_rule @ 58 = "02 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 04 74 72 75 65 0f 6d 69 6e 65 63 72 61 66 74 3a 6f 74 68 65 72 02 31 37";
    set_jigsaw_block @ 59 = "00 00 00 c0 00 00 6f f7 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 0c 6f 74 68 65 72 3a 74 61 72 67 65 74 0a 6f 74 68 65 72 3a 70 6f 6f 6c 0d 6d 69 6e 65 63 72 61 66 74 3a 61 69 72 08 72 6f 6c 6c 61 62 6c 65 f9 ff ff ff 0f 02";
    set_structure_block @ 60 = "00 00 00 c0 00 00 6f f7 03 02 05 68 6f 75 73 65 d0 2f fd 00 30 25 02 03 06 6d 61 72 6b 65 72 3f 40 00 00 c4 fa ff ff ff ff ff ff ff 01 0f";
    set_test_block @ 61 = "00 00 00 c0 00 00 6f f7 03 0c 74 65 73 74 20 6d 65 73 73 61 67 65";
    test_instance_block_action @ 65 = "00 00 00 c0 00 00 6f f7 06 01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 0b 0c 0d 03 01 02 01 08 00 0a 74 65 73 74 20 65 72 72 6f 72";
    use_item_on @ 66 = "01 00 00 00 c0 00 00 6f f7 04 3e 80 00 00 3f 00 00 00 3f 40 00 00 00 01 9c 01";
    use_item @ 67 = "01 fa 01 c2 0c 00 00 41 c8 00 00";
}

#[test]
fn registration_counts_ids_and_locations() {
    assert_eq!(PROTOCOL_VERSION, 777);
    assert_eq!(CLIENTBOUND_TEMPLATE.registrations.len(), 144);
    assert_eq!(SERVERBOUND_TEMPLATE.registrations.len(), 69);
    assert!(ClientboundStartConfigurationPacket::TYPE.is_terminal());
    assert!(ServerboundConfigurationAcknowledgedPacket::TYPE.is_terminal());
    assert!(!ServerboundPlayerLoadedPacket::TYPE.is_terminal());
    assert_eq!(
        CLIENTBOUND_TEMPLATE.id(game_packet_types::CLIENTBOUND_BUNDLE),
        None
    );
    assert_eq!(
        CLIENTBOUND_TEMPLATE.id(game_packet_types::CLIENTBOUND_BUNDLE_DELIMITER),
        Some(0)
    );

    for protocol in [CLIENTBOUND_TEMPLATE, SERVERBOUND_TEMPLATE] {
        for (index, registration) in protocol.registrations.iter().enumerate() {
            assert_eq!(protocol.id(registration.packet_type), Some(index as i32));
            assert_eq!(protocol.by_id(index as i32), Some(registration));
            assert_eq!(registration.packet_type.flow, protocol.flow);
        }
        assert!(protocol.by_id(-1).is_none());
        assert!(
            protocol
                .by_id(protocol.registrations.len() as i32)
                .is_none()
        );
    }
    for (expected, actual, count) in [
        (
            clientbound_packets::IDS,
            ClientboundGamePacket::IMPLEMENTED_IDS,
            44,
        ),
        (
            serverbound_packets::IDS,
            ServerboundGamePacket::IMPLEMENTED_IDS,
            30,
        ),
    ] {
        assert_eq!(expected.len(), count);
        assert_eq!(
            expected.iter().collect::<BTreeSet<_>>(),
            actual.iter().collect()
        );
    }
}

#[test]
fn full_registration_order_matches_canvas() {
    // These hashes cover every ID and resource location from Details.listPackets.
    for (protocol, expected) in [
        (CLIENTBOUND_TEMPLATE, 0x823b_23ae_7907_80a0u64),
        (SERVERBOUND_TEMPLATE, 0x6fa2_0900_8cd8_04ce),
    ] {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for (id, registration) in protocol.registrations.iter().enumerate() {
            for byte in (id as u32)
                .to_be_bytes()
                .into_iter()
                .chain(registration.packet_type.location.bytes())
                .chain([0])
            {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(hash, expected);
    }
}

#[test]
fn entity_debug_names_match_java() {
    for (hex, expected) in [
        (0_u128, "SlimShirt"),
        (0x00112233_4455_6677_8899_aabbccddeeff, "SlimShirt"),
        (0x80000000_0000_0000_0000_000000000000, "SneakShirt"),
        (0x123e4567_e89b_12d3_a456_426614174000, "SlackVoice"),
        (0xffffffff_0000_0000_0000_000000000004, "FarBeard"),
    ] {
        assert_eq!(debug_entity_name(hex.to_be_bytes()), expected);
    }
}

#[test]
fn fixed_point_delta_preserves_unchanged_axes_and_java_rounding() {
    let encode = VecDeltaCodec::encode_coordinate;
    assert_eq!(encode(0.5 / 4096.0), 1);
    assert_eq!(encode(-0.5 / 4096.0), 0);
    assert_eq!(encode(-1.5 / 4096.0), -1);
    assert_eq!(encode(f64::from_bits((0.5_f64 / 4096.0).to_bits() - 1)), 0);
    assert_eq!(encode(f64::NAN), 0);
    assert_eq!(encode(f64::INFINITY), i64::MAX);
    assert_eq!(encode(f64::NEG_INFINITY), i64::MIN);
    assert_eq!(
        VecDeltaCodec::encoding_precision_loss(0.5 / 4096.0),
        0.5 / 4096.0
    );
    assert!(VecDeltaCodec::is_delta_too_big([32_768, 0, 0]));
    assert!(!VecDeltaCodec::is_delta_too_big([-32_768, 0, 32_767]));

    let base = Vec3::new(0.1, 100.1, -45.1);
    let codec = VecDeltaCodec::new(base);
    let path = PositionPath::Stepped(vec![
        PositionStep {
            position: base + Vec3::new(0.25, 0.0, 0.0),
            ticks: 1,
        },
        PositionStep {
            position: base + Vec3::new(0.25, 0.0, -0.5),
            ticks: 7,
        },
    ]);
    let delta = codec.try_encode(&path).unwrap();
    assert_eq!(delta.step_count(), 2);
    assert!(delta.has_delta_x());
    assert!(delta.has_delta_z());
    let PositionPath::Stepped(decoded) = delta.decode(codec) else {
        panic!("expected stepped path")
    };
    assert_eq!(decoded[1].ticks, 7);
    assert_eq!(decoded[1].position.y, base.y);
    assert_eq!(decoded[0].position.x, decoded[1].position.x);
    assert_eq!(codec.get_base(), base);
    assert!(
        codec
            .try_encode(&PositionPath::Linear(base + Vec3::new(8.0, 0.0, 0.0)))
            .is_none()
    );
}

#[test]
fn section_changes_use_varlong_and_signed_section_coordinates() {
    let section_pos = SectionPos { x: -1, y: 2, z: -3 };
    let changes = vec![
        SectionBlockChange {
            relative_pos: 0xabc,
            state_id: 300,
        },
        SectionBlockChange {
            relative_pos: 0x123,
            state_id: 700_000,
        },
    ];
    assert_eq!(section_pos.packed(), -3_145_726);
    assert_eq!(changes[0].relative_coordinates(), [10, 12, 11]);
    let packet = ClientboundSectionBlocksUpdatePacket {
        section_pos,
        changes,
    };
    let wire = bytes("ff ff ff ff ff d0 00 02 02 bc 95 4b a3 82 98 d7 0a");
    assert_eq!(packet.encode().unwrap(), wire);
    assert_eq!(
        ClientboundSectionBlocksUpdatePacket::decode(&wire).unwrap(),
        packet
    );
    assert!(
        SectionBlockChange {
            relative_pos: 4096,
            state_id: 0
        }
        .encode()
        .is_err()
    );
}

#[test]
fn game_master_guards_match_canvas_codec_modifiers() {
    let creative = ServerboundSetCreativeModeSlotPacket {
        slot: -1,
        stack: ItemStack::Empty,
    };
    let raw = creative.encode().unwrap();
    let default = GameProtocolContext::default();
    assert_eq!(
        ServerboundGamePacket::decode(
            ServerboundSetCreativeModeSlotPacket::ID,
            &raw,
            default,
            None
        )
        .unwrap_err()
        .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        ServerboundGamePacket::SetCreativeModeSlot(creative)
            .encode(default)
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        ServerboundGamePacket::decode(
            ServerboundTestInstanceBlockActionPacket::ID,
            &[],
            default,
            None
        )
        .unwrap_err()
        .kind(),
        ErrorKind::PermissionDenied
    );

    let complete = ServerboundCommandSuggestionPacket {
        id: 0,
        command: "x".repeat(257),
    };
    let raw = complete.encode().unwrap();
    assert!(
        ServerboundGamePacket::decode(
            ServerboundCommandSuggestionPacket::ID,
            &raw,
            GAME_MASTER,
            None
        )
        .is_ok()
    );
    assert_eq!(
        ServerboundGamePacket::decode(ServerboundCommandSuggestionPacket::ID, &raw, default, None)
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        ServerboundGamePacket::CommandSuggestion(complete)
            .encode(default)
            .unwrap(),
        raw
    );
}

#[test]
fn invalid_wire_lengths_ordinals_and_values_are_errors() {
    assert!(ClientboundBlockChangedAckPacket::decode(&bytes("80 80 80 80 10")).is_err());
    assert!(ClientboundAwardStatsPacket::decode(&bytes("ff ff ff ff 0f")).is_err());
    assert!(ClientboundDebugSamplePacket::decode(&bytes("ff ff ff ff 07")).is_err());
    assert!(ClientboundMoveEntityPos::decode(&bytes("00 fe ff ff ff 07")).is_err());
    assert!(ClientboundOpenBookPacket::decode(&[2]).is_err());
    assert!(ServerboundRenameItemPacket::decode(&[2, 0xC0, 0xAF]).is_err());
    assert!(ServerboundSetGameRulePacket::decode(&[0x81, 0x01]).is_err());
    assert!(ServerboundDebugSubscriptionRequestPacket::decode(&[33]).is_err());
    assert!(ClientboundDebugEventPacket::decode(&[0]).is_err());
    assert!(ClientboundDebugEventPacket::decode(&[16]).is_err());
    assert!(
        ClientboundSectionBlocksUpdatePacket::decode(&bytes(
            "00 00 00 00 00 00 00 00 01 ff ff ff ff ff ff ff ff ff 02"
        ))
        .is_err()
    );
    assert!(ClientboundHurtAnimationPacket::decode(&bytes("00 7f 80 00 00")).is_err());
    assert!(ServerboundMovePlayerRot::decode(&bytes("7f c0 00 00 00 00 00 00 00")).is_err());
    assert!(
        ServerboundMovePlayerPos::decode(&bytes(
            "7f f8 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
        ))
        .is_err()
    );
    assert!(PacketReader::new(&vec![0; MAX_PACKET_BODY + 1], None).is_err());

    let name = "😀".repeat(16384);
    assert!(ServerboundRenameItemPacket { name }.encode().is_err());
}

#[test]
fn movement_and_structure_clamps_follow_canvas_limits() {
    let pos = ServerboundMovePlayerPos {
        position: Vec3::new(f64::INFINITY, -1.0e300, f64::NEG_INFINITY),
        flags: PlayerMoveFlags {
            on_ground: true,
            horizontal_collision: true,
        },
    };
    let packet = ServerboundMovePlayerPacket::Pos(
        ServerboundMovePlayerPos::decode(&pos.encode().unwrap()).unwrap(),
    );
    assert_eq!(
        packet.clamped_position(),
        Some(Vec3::new(30_000_000.0, -20_000_000.0, -30_000_000.0))
    );
    assert!(packet.has_position());
    assert!(!packet.has_rotation());
    assert_eq!(packet.flags().encode().unwrap(), [3]);

    let body =
        bytes("00 00 00 00 00 00 00 00 00 00 00 80 7f 01 ff 7f 02 00 00 00 40 00 00 00 00 0a");
    let packet = ServerboundSetStructureBlockPacket::decode(&body).unwrap();
    assert_eq!(packet.offset, [-48, 48, 1]);
    assert_eq!(packet.size, [0, 48, 2]);
    assert_eq!(packet.integrity, 1.0);
    assert_eq!(
        packet.flags,
        StructureFlags {
            show_air: true,
            strict: true,
            ..Default::default()
        }
    );
}

#[test]
fn optional_and_alternative_payloads() {
    let signature = ClientboundDeleteChatPacket {
        signature: PackedMessageSignature::Full(Box::new([0x5a; 256])),
    };
    let encoded = signature.encode().unwrap();
    assert_eq!(encoded.len(), 257);
    assert_eq!(encoded[0], 0);
    assert_eq!(
        ClientboundDeleteChatPacket::decode(&encoded).unwrap(),
        signature
    );
    assert_eq!(
        ServerboundSeenAdvancementsPacket::decode(&[1]).unwrap(),
        ServerboundSeenAdvancementsPacket::ClosedScreen
    );

    for location in [
        WaypointLocation::Empty,
        WaypointLocation::Chunk(ChunkPos::new(-1, 3)),
        WaypointLocation::Azimuth(0.5),
    ] {
        let waypoint = TrackedWaypoint {
            id: WaypointId::Name("locator".into()),
            icon: WaypointIcon {
                style: "minecraft:default".parse().unwrap(),
                color: None,
            },
            location,
        };
        assert_eq!(
            TrackedWaypoint::decode(&waypoint.encode().unwrap()).unwrap(),
            waypoint
        );
    }

    assert_eq!(
        ClientboundSelectAdvancementsTabPacket::decode(&[0])
            .unwrap()
            .tab,
        None
    );
    assert_eq!(ItemStack::decode(&[0]).unwrap(), ItemStack::Empty);
}

#[test]
fn untrusted_item_patch_requires_complete_component_payloads() {
    // Count, item ID, added/removed counts, damage ID, then its delimited VarInt.
    assert!(ServerboundSetCreativeModeSlotPacket::decode(&[0, 5, 1, 1, 1, 0, 3, 2, 1, 0]).is_err());
    assert!(ServerboundSetCreativeModeSlotPacket::decode(&[0, 5, 100, 1, 0, 0]).is_err());
    assert!(ItemStack::decode(&[1, 1, 2, 0, 3, 1, 3, 2]).is_err());
    assert!(ItemStack::decode(&[1, 1, 0, 1, 127]).is_err());
}

#[test]
fn listener_dispatch_distinguishes_packet_types_and_suppresses_server_errors() {
    #[derive(Default)]
    struct Listener {
        attacked: Option<i32>,
        failure: Option<PacketType>,
    }

    impl ServerPacketListener for Listener {
        fn on_packet_error(&mut self, packet_type: PacketType, _: std::io::Error) {
            self.failure = Some(packet_type);
        }
    }
    impl ServerGamePacketListener for Listener {
        fn handle_attack(&mut self, packet: &ServerboundAttackPacket) -> std::io::Result<()> {
            self.attacked = Some(packet.entity_id);
            Err(std::io::Error::other("test handler failure"))
        }
    }

    let packet = ServerboundGamePacket::Attack(ServerboundAttackPacket { entity_id: 3 });
    let mut listener = Listener::default();
    packet.dispatch(&mut listener);
    assert_eq!(listener.attacked, Some(3));
    assert_eq!(
        listener.failure,
        Some(game_packet_types::SERVERBOUND_ATTACK)
    );
}

#[test]
fn operator_packet_codecs_require_complete_bodies() {
    fn check<P: WireCodec + PartialEq + std::fmt::Debug>(hex: &str) {
        let mut body = bytes(hex);
        let packet = P::decode(&body).unwrap();
        assert_eq!(packet.encode().unwrap(), body);
        for end in 0..body.len() {
            assert!(P::decode(&body[..end]).is_err(), "accepted prefix of {hex}");
        }
        body.push(0);
        assert!(P::decode(&body).is_err(), "accepted suffix of {hex}");
    }

    check::<ServerboundConfigurationAcknowledgedPacket>("");
    check::<ServerboundDebugSubscriptionRequestPacket>("03 00 0a 0e");
    check::<ServerboundJigsawGeneratePacket>("00 00 00 c0 00 00 6f f7 ff ff ff ff 0f 01");
    check::<ServerboundPongPacket>("fe dc ba 98");
    check::<ServerboundPingRequestPacket>("80 00 00 00 00 00 00 00");
    check::<ServerboundSetCommandBlockPacket>("00 00 00 c0 00 00 6f f7 01 61 02 07");
    check::<ServerboundSetCommandMinecartPacket>("91 01 01 61 01");
    check::<ServerboundSetJigsawBlockPacket>(
        "00 00 00 00 00 00 00 00 03 61 3a 62 03 61 3a 63 03 61 3a 64 00 07 61 6c 69 67 6e 65 64 00 00",
    );
    check::<ServerboundSetStructureBlockPacket>(
        "00 00 00 c0 00 00 6f f7 03 02 05 68 6f 75 73 65 d0 2f fd 00 30 25 02 03 06 6d 61 72 6b 65 72 3f 40 00 00 c4 fa ff ff ff ff ff ff ff 01 0f",
    );
    check::<ServerboundSetTestBlockPacket>("00 00 00 c0 00 00 6f f7 03 01 61");
    check::<ServerboundTestInstanceBlockActionPacket>(
        "00 00 00 c0 00 00 6f f7 06 01 0e 6d 69 6e 65 63 72 61 66 74 3a 74 65 73 74 0b 0c 0d 03 01 02 01 08 00 0a 74 65 73 74 20 65 72 72 6f 72",
    );
}

#[test]
fn operator_packet_codecs_validate_semantic_bounds() {
    fn reject_at<P: WireCodec>(hex: &str, index: usize, value: u8) {
        let mut body = bytes(hex);
        body[index] = value;
        assert!(P::decode(&body).is_err());
    }
    assert!(ServerboundDebugSubscriptionRequestPacket::decode(&[33]).is_err());
    assert!(ServerboundDebugSubscriptionRequestPacket::decode(&[1, 16]).is_err());
    assert_eq!(
        ServerboundDebugSubscriptionRequestPacket::decode(&[2, 0, 0])
            .unwrap()
            .subscriptions
            .len(),
        1
    );
    reject_at::<ServerboundJigsawGeneratePacket>(
        "00 00 00 00 00 00 00 00 ff ff ff ff 0f 01",
        12,
        16,
    );
    reject_at::<ServerboundSetCommandBlockPacket>("00 00 00 00 00 00 00 00 00 02 00", 9, 3);
    reject_at::<ServerboundSetCommandMinecartPacket>("00 01 61 00", 2, 0xff);
    reject_at::<ServerboundSetJigsawBlockPacket>(
        "00 00 00 00 00 00 00 00 03 61 3a 62 03 61 3a 63 03 61 3a 64 00 00 00 00",
        9,
        b'A',
    );
    let structure = "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 3f 80 00 00 00 00";
    for (index, ordinal) in [(8, 4), (9, 4), (17, 3), (18, 4)] {
        reject_at::<ServerboundSetStructureBlockPacket>(structure, index, ordinal);
    }
    let mut oversized = bytes(structure);
    oversized.splice(19..20, [0x81, 1].into_iter().chain([b'x'; 129]));
    assert!(ServerboundSetStructureBlockPacket::decode(&oversized).is_err());
    reject_at::<ServerboundSetTestBlockPacket>("00 00 00 00 00 00 00 00 03 00", 8, 4);
    let instance = "00 00 00 00 00 00 00 00 06 00 01 02 03 03 01 02 00";
    for (index, ordinal) in [(8, 7), (13, 4), (15, 3), (16, 1)] {
        reject_at::<ServerboundTestInstanceBlockActionPacket>(instance, index, ordinal);
    }
}
