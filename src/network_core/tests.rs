use super::{
    codec::{IdDispatchCodec, StreamCodec},
    protocol::{
        BundlerInfo, ConnectionProtocol, DetailsProvider, Packet, PacketFlow, PacketMetadata,
        PacketType, ProtocolInfoBuilder, WirePacket,
        common::{
            ClientboundClearDialogPacket, ClientboundDisconnectPacket, ClientboundUpdateTagsPacket,
            CommonPacketTypes, NetworkPayload,
            custom::{self as payload, DiscardedPayload, TypeAndCodec},
        },
        configuration::{
            ClientboundResetChatPacket, ClientboundUpdateEnabledFeaturesPacket,
            ConfigurationPacketTypes,
        },
        cookie::CookiePacketTypes,
        handshake::HandshakePacketTypes,
        login::{
            ClientboundCustomQueryPacket, LoginPacketTypes, ServerboundCustomQueryAnswerPacket,
            custom::{
                DiscardedQueryAnswerPayload, DiscardedQueryPayload, PlayerInfoChannelPayload,
                QueryAnswerPayload, QueryPayload,
            },
        },
        packet_types,
        ping::PingPacketTypes,
        status::StatusPacketTypes,
    },
    syncher::EntityDataSerializer,
    *,
};
use crate::{chat::Component, components::DataComponentPatch, nbt::Tag, phys::Vec3};
use std::{
    any::Any,
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

fn hex(value: &str) -> Vec<u8> {
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap())
        .collect()
}

fn id(value: &str) -> Identifier {
    Identifier::parse(value).unwrap()
}

fn encode<T: WirePacket>(packet: &T) -> Vec<u8> {
    let mut bytes = Vec::new();
    packet.write(&mut PacketWriter::new(&mut bytes)).unwrap();
    bytes
}

fn round_trip<T: WirePacket + PartialEq + std::fmt::Debug>(packet: T, expected: &str) {
    let bytes = encode(&packet);
    assert_eq!(bytes, hex(expected));
    let mut input = PacketReader::new(&bytes);
    assert_eq!(T::read(&mut input).unwrap(), packet);
    assert_eq!(input.remaining(), 0);
}

#[test]
fn lp_vec3_canvas_vectors() {
    // Produced by the assembled LpVec3 with Netty 4.2.16.Final and Java 25.
    let minimum = LpVec3::ABS_MIN_VALUE;
    let vectors = [
        ([0.0, 0.0, 0.0], "00", [0, 0, 0]),
        ([1e-6, -1e-6, 0.0], "00", [0, 0, 0]),
        (
            [0.25, -0.5, 1.0],
            "f97ffffc8002",
            [0x3fd0004001000400, 0xbfdfff7ffdfff800, 0x3ff0000000000000],
        ),
        (
            [4.0, 0.0, -2.0],
            "f4ff4000ffff01",
            [0x4010000000000000, 0, 0xbfffff7ffdfff800],
        ),
        (
            [511.1, 7.5, -30.0],
            "0cff787f03bf8001",
            [0x407ff17fc5ff17fc, 0x401e007801e00780, 0xc03e007801e00780],
        ),
        (
            [512.0, -512.0, 0.0],
            "f4ff7ffe00038001",
            [0x4080000000000000, 0xc080000000000000, 0],
        ),
        (
            [65536.0, -8192.0, 0.5],
            "f4ff7ffedfff808001",
            [0x40f0000000000000, 0xc0c0004001000400, 0],
        ),
        (
            [f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
            "ffff0001fff9ffffffff0f",
            [0, 0x420ffffffff80000, 0xc20ffffffff80000],
        ),
        (
            [f64::MAX, -0.0, -1e20],
            "f7ff0000ffffffffffff0f",
            [0x420ffffffff80000, 0, 0xc20ffffffff80000],
        ),
        (
            [minimum, -minimum, 0.0],
            "01007ffefffe",
            [0x3f10004001000000, 0, 0],
        ),
        ([minimum.next_down(), 0.0, 0.0], "00", [0, 0, 0]),
        (
            [8589934592.0, -8589934592.0, 0.0],
            "f4ff7ffe00038080808008",
            [0x4200000000000000, 0xc200000000000000, 0],
        ),
        (
            [-0.5000000000000001, 0.49999999999999994, -1.0],
            "f9ff00017ffc",
            [0xbfe0004001000400, 0x3fe0004001000400, 0xbff0000000000000],
        ),
        (
            [1.0000000000000002, -2.0000000000000004, 3.0000000000000004],
            "fc7fdffc7ffe01",
            [0x3ff0004001000400, 0xc000004001000400, 0x4007ffdfff7ffe00],
        ),
    ];
    for ([x, y, z], wire, decoded_bits) in vectors {
        let mut bytes = Vec::new();
        LpVec3::write(&mut PacketWriter::new(&mut bytes), Vec3::new(x, y, z));
        assert_eq!(bytes, hex(wire));
        for end in 0..bytes.len() {
            assert!(LpVec3::read(&mut PacketReader::new(&bytes[..end])).is_err());
        }
        bytes.push(42);
        let mut input = PacketReader::new(&bytes);
        let decoded = LpVec3::read(&mut input).unwrap();
        assert_eq!(decoded.to_array().map(f64::to_bits), decoded_bits);
        assert_eq!(input.unread_bytes(), [42]);
    }
    assert_eq!(
        LpVec3::read(&mut PacketReader::new(&hex("fbffffffffff")))
            .unwrap()
            .to_array(),
        [3.0; 3]
    );
}

#[test]
fn utf8_java_code_unit_and_byte_bounds() {
    assert_eq!(Utf8String::max_encoded_utf_length(32767), 98301);
    let mut bytes = Vec::new();
    Utf8String::write(&mut PacketWriter::new(&mut bytes), "é€🦀", 4).unwrap();
    assert_eq!(bytes, hex("09c3a9e282acf09fa680"));
    assert_eq!(
        Utf8String::read(&mut PacketReader::new(&bytes), 4).unwrap(),
        "é€🦀"
    );
    assert!(Utf8String::write(&mut PacketWriter::new(&mut bytes), "🦀", 1).is_err());
    assert!(matches!(
        Utf8String::read(&mut PacketReader::new(&hex("0461616161")), 2),
        Err(NetworkError::Limit {
            field: "UTF-16",
            ..
        })
    ));
    assert!(matches!(
        Utf8String::read(&mut PacketReader::new(&hex("04")), 1),
        Err(NetworkError::Limit {
            field: "encoded UTF-8",
            ..
        })
    ));
    assert!(matches!(
        Utf8String::read(&mut PacketReader::new(&hex("8080808008")), 8),
        Err(NetworkError::NegativeLength(i32::MIN))
    ));
    assert!(matches!(
        Utf8String::read(&mut PacketReader::new(&[3, b'a']), 1),
        Err(NetworkError::Truncated { .. })
    ));
    let limit = Utf8String::DEFAULT_MAX_LENGTH;
    let long = "€".repeat(limit);
    bytes.clear();
    Utf8String::write(&mut PacketWriter::new(&mut bytes), &long, limit).unwrap();
    assert_eq!(
        Utf8String::read(&mut PacketReader::new(&bytes), limit).unwrap(),
        long
    );
    assert!(
        Utf8String::write(
            &mut PacketWriter::new(&mut bytes),
            &"€".repeat(limit + 1),
            limit
        )
        .is_err()
    );
}

#[test]
fn utf8_java_malformed_sequences() {
    let fixtures: &[(&[u16], &str, &str)] = &[
        (&[0xd800], "013f", "?"),
        (&[0xdc00], "013f", "?"),
        (&[0xd800, 0x00e9], "023fe9", "?�"),
        (&[0xd800, 0xd800], "023f3f", "??"),
        (&[0xd800, 0xdc00], "04f0908080", "𐀀"),
        (&[0xd800, 0x20ac], "023fac", "?�"),
    ];
    for (units, wire, decoded) in fixtures {
        let mut output = Vec::new();
        Utf8String::write_utf16(&mut PacketWriter::new(&mut output), units, units.len()).unwrap();
        assert_eq!(output, hex(wire));
        assert_eq!(
            Utf8String::read(&mut PacketReader::new(&output), units.len()).unwrap(),
            *decoded
        );
        assert!(
            Utf8String::write_utf16(&mut PacketWriter::new(&mut output), units, units.len() - 1)
                .is_err()
        );
    }
    for (wire, decoded) in [
        ("03eda080", "�"),
        ("02eda0", "�"),
        ("03eda041", "�A"),
        ("02edff", "��"),
        ("03e08080", "���"),
        ("04f4908080", "����"),
        ("03e1a041", "�A"),
        ("02e1a0", "�"),
    ] {
        assert_eq!(
            Utf8String::read(&mut PacketReader::new(&hex(wire)), 4).unwrap(),
            decoded
        );
    }
}

#[test]
fn friendly_buffer_wire_and_registry_child() {
    let mut bytes = Vec::new();
    let mut writer = PacketWriter::new(&mut bytes);
    writer.write_var_i32(i32::MIN);
    writer.write_var_i64(i64::MIN);
    writer.write_i32(-3);
    writer.write_f64(f64::NEG_INFINITY);
    writer.write_byte_array(b"ok", 2).unwrap();
    let mut input = PacketReader::new(&bytes);
    assert_eq!(input.read_var_i32().unwrap(), i32::MIN);
    assert_eq!(input.read_var_i64().unwrap(), i64::MIN);
    assert_eq!(input.read_i32().unwrap(), -3);
    assert_eq!(input.read_f64().unwrap(), f64::NEG_INFINITY);
    assert_eq!(input.read_byte_array(2).unwrap(), b"ok");
    assert!(input.read_u8().is_err());
    assert!(matches!(
        PacketReader::new(&[128; 6]).read_var_i32(),
        Err(NetworkError::VarIntTooLong)
    ));
    assert!(matches!(
        PacketReader::new(&[128; 5]).read_var_i32(),
        Err(NetworkError::Truncated { .. })
    ));
    assert_eq!(
        PacketReader::new(&hex("8080808070"))
            .read_var_i32()
            .unwrap(),
        0
    );

    let buf = RegistryFriendlyByteBuf::decorator(&TestRegistry);
    let mut reader = buf.reader(&[3, 4]);
    let mut child = reader.child(1).unwrap();
    assert_eq!(
        child
            .read_registry_entry("minecraft:data_component_type")
            .unwrap(),
        id("damage")
    );
    assert_eq!(reader.remaining(), 1);
    assert!(matches!(
        PacketReader::new(&[3]).read_registry_entry("minecraft:data_component_type"),
        Err(NetworkError::MissingRegistryContext)
    ));
    assert!(Identifier::parse("..:foo").is_err());
    assert!(Identifier::parse("example:bad?name").is_err());
    assert!(Identifier::parse(&"a".repeat(21836)).is_err());
    assert!(Identifier::parse(&"a".repeat(21835)).is_ok());
    assert_eq!(id(":a"), id("minecraft:a"));
}

#[test]
fn id_dispatch_bounds_duplicate_and_error_decoration() {
    let unit = StreamCodec::unit(("first", 42));
    let mut builder = IdDispatchCodec::builder(|value: &(&str, i32)| value.0);
    builder
        .add("first", unit.clone())
        .add("first", unit.clone());
    assert!(matches!(
        builder.build(),
        Err(NetworkError::DuplicateType(_))
    ));
    let mut builder = IdDispatchCodec::builder(|value: &(&str, i32)| value.0);
    builder
        .add("first", unit)
        .add(
            "second",
            StreamCodec::new(
                |input| Ok(("second", input.read_i32()?)),
                |output, value| {
                    output.write_i32(value.1);
                    Ok(())
                },
            ),
        )
        .add(
            "skip",
            StreamCodec::new(
                |_| {
                    Err(NetworkError::SkipPacketDecoder(Box::new(
                        NetworkError::Invalid("skip"),
                    )))
                },
                |_, _| {
                    Err(NetworkError::Undecorated(Box::new(NetworkError::Invalid(
                        "skip",
                    ))))
                },
            ),
        );
    let codec = builder.build().unwrap();
    let mut bytes = Vec::new();
    codec
        .encode(&mut PacketWriter::new(&mut bytes), &("second", 7))
        .unwrap();
    assert_eq!(bytes, [1, 0, 0, 0, 7]);
    assert_eq!(
        codec.decode(&mut PacketReader::new(&bytes)).unwrap(),
        ("second", 7)
    );
    assert!(matches!(
        codec.decode(&mut PacketReader::new(&[1])),
        Err(NetworkError::Codec {
            encoding: false,
            ..
        })
    ));
    assert!(matches!(
        codec.decode(&mut PacketReader::new(&[2])),
        Err(NetworkError::SkipPacketDecoder(_))
    ));
    assert!(matches!(
        codec.decode(&mut PacketReader::new(&[3])),
        Err(NetworkError::UnknownPacketId(3))
    ));
    assert!(matches!(
        codec.decode(&mut PacketReader::new(&hex("8080808008"))),
        Err(NetworkError::UnknownPacketId(i32::MIN))
    ));
    assert!(matches!(
        codec.encode(&mut PacketWriter::new(&mut bytes), &("skip", 0)),
        Err(NetworkError::Undecorated(_))
    ));
    assert!(matches!(
        codec.encode(&mut PacketWriter::new(&mut bytes), &("unknown", 0)),
        Err(NetworkError::UnknownType(_))
    ));
}

struct TestRegistry;

impl RegistryLookup for TestRegistry {
    fn name(&self, registry: &str, id: u32) -> Option<&str> {
        match (registry, id) {
            ("minecraft:data_component_type", 3) => Some("minecraft:damage"),
            ("minecraft:data_component_type", 4) => Some("minecraft:unbreakable"),
            ("minecraft:item", 0) => Some("minecraft:air"),
            ("minecraft:item", 1022) => Some("minecraft:gold_ingot"),
            _ => None,
        }
    }

    fn id(&self, registry: &str, name: &str) -> Option<u32> {
        [0, 3, 4, 1022]
            .into_iter()
            .find(|id| self.name(registry, *id) == Some(name))
    }
}

#[test]
fn hashed_stack_and_patch_canvas_wire_and_match() {
    let hasher = |name: &str, value: &Tag| {
        assert_eq!(name, "minecraft:damage");
        if value == &Tag::Int(7) {
            0x89ab_cdefu32 as i32
        } else {
            0
        }
    };
    let item = id("gold_ingot");
    let mut patch = DataComponentPatch::default();
    patch.set("minecraft:damage", Tag::Int(7));
    patch.remove("minecraft:unbreakable");
    let stack = ItemStackRef {
        item: &item,
        count: 128,
        components: &patch,
    };
    let expected = HashedStack::create(stack, &hasher).unwrap();
    let expected_map = HashedPatchMap::create(&patch, &hasher).unwrap();
    let decorated = RegistryFriendlyByteBuf::decorator(&TestRegistry);
    let mut map_bytes = Vec::new();
    expected_map
        .write(&mut decorated.writer(&mut map_bytes))
        .unwrap();
    assert_eq!(map_bytes, hex("010389abcdef0104"));
    assert_eq!(
        HashedPatchMap::read(&mut decorated.reader(&map_bytes)).unwrap(),
        expected_map
    );
    let mut bytes = Vec::new();
    expected.write(&mut decorated.writer(&mut bytes)).unwrap();
    assert_eq!(bytes, hex("01fe078001010389abcdef0104"));
    for end in 0..bytes.len() {
        assert!(HashedStack::read(&mut decorated.reader(&bytes[..end])).is_err());
    }
    let decoded = HashedStack::read(&mut decorated.reader(&bytes)).unwrap();
    assert_eq!(decoded, expected);
    assert!(decoded.matches(stack, &hasher));
    let mut alias = DataComponentPatch::default();
    alias.set("damage", Tag::Int(7));
    alias.remove("unbreakable");
    assert!(expected_map.matches(&alias, &hasher));
    assert!(!decoded.matches(
        ItemStackRef {
            count: 127,
            ..stack
        },
        &hasher
    ));
    assert!(!decoded.matches(
        ItemStackRef {
            item: &id("iron_ingot"),
            ..stack
        },
        &hasher
    ));
    let mut changed = patch.clone();
    changed.set("minecraft:damage", Tag::Int(8));
    assert!(!decoded.matches(
        ItemStackRef {
            components: &changed,
            ..stack
        },
        &hasher
    ));
    assert!(!expected_map.matches(&DataComponentPatch::default(), &hasher));
    let empty = ItemStackRef {
        count: i32::MIN,
        ..stack
    };
    assert_eq!(
        HashedStack::create(empty, &hasher).unwrap(),
        HashedStack::EMPTY
    );
    assert!(HashedStack::EMPTY.matches(empty, &hasher));
    assert_eq!(
        HashedStack::read(&mut PacketReader::new(&[0])).unwrap(),
        HashedStack::EMPTY
    );
    assert!(matches!(
        HashedPatchMap::read(&mut decorated.reader(&hex("8102"))),
        Err(NetworkError::Limit { max: 256, .. })
    ));
    assert!(matches!(
        HashedPatchMap::read(&mut decorated.reader(&hex("008102"))),
        Err(NetworkError::Limit { max: 256, .. })
    ));
    assert!(matches!(
        HashedPatchMap::read(&mut decorated.reader(&[1, 5])),
        Err(NetworkError::UnknownRegistryId { id: 5, .. })
    ));
}

#[test]
fn clear_disconnect_tags_reset_and_features_canvas_wire() {
    round_trip(ClientboundClearDialogPacket::INSTANCE, "");
    round_trip(ClientboundResetChatPacket::INSTANCE, "");
    round_trip(
        ClientboundDisconnectPacket {
            reason: Component::literal("Bye"),
        },
        "080003427965",
    );
    round_trip(
        ClientboundUpdateTagsPacket {
            tags: [(
                id("block"),
                NetworkPayload {
                    tags: [(id("test:a"), vec![0, 300, -1])].into(),
                },
            )]
            .into(),
        },
        "010f6d696e6563726166743a626c6f636b0106746573743a610300ac02ffffffff0f",
    );
    round_trip(
        ClientboundUpdateEnabledFeaturesPacket {
            features: [id("vanilla")].into(),
        },
        "01116d696e6563726166743a76616e696c6c61",
    );
    assert!(ClientboundDisconnectPacket::read(&mut PacketReader::new(&[0])).is_err());
    assert!(ClientboundDisconnectPacket::read(&mut PacketReader::new(&[8, 0, 4, b'a'])).is_err());
    assert!(ClientboundUpdateTagsPacket::read(&mut PacketReader::new(&hex("ffffffff0f"))).is_err());
    assert!(
        ClientboundUpdateEnabledFeaturesPacket::read(&mut PacketReader::new(&hex("ffffffff07")))
            .is_err()
    );
}

#[test]
fn login_queries_canvas_wire_and_payload_edges() {
    let query = ClientboundCustomQueryPacket {
        transaction_id: -3,
        payload: QueryPayload::PlayerInfo(PlayerInfoChannelPayload {
            id: id("test:q"),
            bytes: vec![1, 2, 3],
        }),
    };
    let bytes = encode(&query);
    assert_eq!(bytes, hex("fdffffff0f06746573743a71010203"));
    let mut input = PacketReader::new(&bytes);
    let decoded = ClientboundCustomQueryPacket::read(&mut input).unwrap();
    assert_eq!(
        decoded,
        ClientboundCustomQueryPacket {
            transaction_id: -3,
            payload: QueryPayload::Discarded(DiscardedQueryPayload { id: id("test:q") }),
        }
    );
    assert_eq!(input.remaining(), 0);
    assert_eq!(encode(&decoded), hex("fdffffff0f06746573743a71"));
    round_trip(
        ServerboundCustomQueryAnswerPacket {
            transaction_id: 300,
            payload: Some(QueryAnswerPayload {
                bytes: vec![1, 2, 3],
            }),
        },
        "ac0201010203",
    );
    round_trip(
        ServerboundCustomQueryAnswerPacket::<QueryAnswerPayload> {
            transaction_id: i32::MIN,
            payload: None,
        },
        "808080800800",
    );
    round_trip(
        ServerboundCustomQueryAnswerPacket {
            transaction_id: 0,
            payload: Some(QueryAnswerPayload::default()),
        },
        "0001",
    );
    let mut discarded = Vec::new();
    ServerboundCustomQueryAnswerPacket {
        transaction_id: 0,
        payload: Some(DiscardedQueryAnswerPayload::INSTANCE),
    }
    .write_payload(&mut PacketWriter::new(&mut discarded))
    .unwrap();
    assert_eq!(discarded, [0, 1]);
    let limit = ClientboundCustomQueryPacket::<QueryPayload>::MAX_PAYLOAD_SIZE;
    let mut bytes = encode(&decoded);
    bytes.resize(bytes.len() + limit, 0);
    assert_eq!(
        ClientboundCustomQueryPacket::read(&mut PacketReader::new(&bytes)).unwrap(),
        decoded
    );
    bytes.push(0);
    assert!(matches!(
        ClientboundCustomQueryPacket::read(&mut PacketReader::new(&bytes)),
        Err(NetworkError::Limit { max: 1_048_576, .. })
    ));
    bytes.resize(2 + limit, 42);
    bytes[..2].copy_from_slice(&[0, 2]); // Netty booleans treat any nonzero byte as true.
    assert_eq!(
        ServerboundCustomQueryAnswerPacket::read(&mut PacketReader::new(&bytes))
            .unwrap()
            .payload
            .unwrap()
            .bytes
            .len(),
        limit
    );
    bytes.push(0);
    assert!(matches!(
        ServerboundCustomQueryAnswerPacket::read(&mut PacketReader::new(&bytes)),
        Err(NetworkError::Limit { max: 1_048_576, .. })
    ));
}

#[test]
fn custom_payload_registered_and_paper_fallback() {
    let clientbound = payload::clientbound_codec().unwrap();
    let serverbound = payload::serverbound_codec().unwrap();
    let encode = |codec: &StreamCodec<payload::Payload>, packet: payload::Payload| {
        let mut bytes = Vec::new();
        codec
            .encode(&mut PacketWriter::new(&mut bytes), &packet)
            .unwrap();
        bytes
    };
    let bytes = encode(&clientbound, Box::new(payload::BrandPayload("test".into())));
    assert_eq!(bytes, hex("0f6d696e6563726166743a6272616e640474657374"));
    let decoded = clientbound.decode(&mut PacketReader::new(&bytes)).unwrap();
    assert_eq!(
        (decoded.as_ref() as &dyn Any).downcast_ref::<payload::BrandPayload>(),
        Some(&payload::BrandPayload("test".into()))
    );
    let bytes = encode(
        &serverbound,
        Box::new(DiscardedPayload {
            id: id("brand"),
            data: vec![1, 2, 3],
        }),
    );
    assert_eq!(bytes, hex("0f6d696e6563726166743a6272616e64010203"));
    let decoded = serverbound.decode(&mut PacketReader::new(&bytes)).unwrap();
    assert_eq!(decoded.payload_type().id, id("brand"));
    assert_eq!(encode(&serverbound, decoded), bytes);

    for (codec, max) in [
        (clientbound, payload::CLIENTBOUND_MAX_PAYLOAD_SIZE),
        (serverbound, payload::SERVERBOUND_MAX_PAYLOAD_SIZE),
    ] {
        let packet = DiscardedPayload {
            id: id("test:any"),
            data: vec![77; max],
        };
        let mut bytes = encode(&codec, Box::new(packet.clone()));
        let decoded = codec.decode(&mut PacketReader::new(&bytes)).unwrap();
        assert_eq!(
            (decoded.as_ref() as &dyn Any).downcast_ref::<DiscardedPayload>(),
            Some(&packet)
        );
        bytes.push(0);
        assert!(matches!(
            codec.decode(&mut PacketReader::new(&bytes)),
            Err(NetworkError::Limit { .. })
        ));
    }

    let ty = payload::Type::create_type("brand").unwrap();
    let duplicate = || {
        TypeAndCodec::new(
            ty.clone(),
            StreamCodec::unit(payload::BrandPayload("test".into())),
        )
    };
    assert!(matches!(
        payload::dispatch_codec(
            |id| DiscardedPayload::fallback(id, 17),
            [duplicate(), duplicate()]
        ),
        Err(NetworkError::DuplicateType(_))
    ));
}

#[derive(Clone, Debug, PartialEq)]
enum BundledPacket {
    Delimiter,
    Payload(i32),
    Bundle(Vec<Self>),
}

const DELIMITER: PacketType =
    PacketType::new(PacketFlow::Clientbound, "minecraft:bundle_delimiter");
const BUNDLE: PacketType = PacketType::new(PacketFlow::Clientbound, "minecraft:bundle");
const ITEM: PacketType = PacketType::new(PacketFlow::Clientbound, "minecraft:test_item");

impl Packet for BundledPacket {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata::new(match self {
            Self::Delimiter => DELIMITER,
            Self::Payload(_) => ITEM,
            Self::Bundle(_) => BUNDLE,
        })
    }
}

fn bundler_info() -> BundlerInfo<BundledPacket> {
    BundlerInfo::create_for_packet(
        BUNDLE,
        BundledPacket::Delimiter,
        BundledPacket::Bundle,
        |packet| match packet {
            BundledPacket::Bundle(children) => Some(children),
            _ => None,
        },
        |packet, delimiter| packet == delimiter,
    )
}

#[test]
fn bundle_delimiters_and_4096_packet_limit() {
    let delimiter = BundledPacket::Delimiter;
    let info = bundler_info();
    assert!(
        info.start_packet_bundling(&BundledPacket::Payload(-1))
            .is_none()
    );
    let mut empty = info.start_packet_bundling(&delimiter).unwrap();
    assert_eq!(
        empty.add_packet(delimiter.clone()).unwrap(),
        Some(BundledPacket::Bundle(vec![]))
    );
    let mut bundler = info.start_packet_bundling(&delimiter).unwrap();
    for index in 0..4096 {
        assert!(
            bundler
                .add_packet(BundledPacket::Payload(index))
                .unwrap()
                .is_none()
        );
    }
    assert!(matches!(
        bundler.add_packet(BundledPacket::Payload(-1)),
        Err(NetworkError::Limit {
            actual: 4097,
            max: 4096,
            ..
        })
    ));
    let bundle = bundler.add_packet(delimiter.clone()).unwrap().unwrap();
    assert!(matches!(
        bundler.add_packet(delimiter.clone()),
        Err(NetworkError::BundleClosed)
    ));
    let mut unbundled = Vec::new();
    info.unbundle_packet(&bundle, |packet| unbundled.push(packet.clone()));
    assert_eq!(unbundled.len(), 4098);
    assert_eq!(unbundled.first(), Some(&delimiter));
    assert_eq!(unbundled.last(), Some(&delimiter));
    assert_eq!(
        &unbundled[1..4097],
        (0..4096).map(BundledPacket::Payload).collect::<Vec<_>>()
    );
    unbundled.clear();
    info.unbundle_packet(&BundledPacket::Payload(99), |packet| {
        unbundled.push(packet.clone())
    });
    assert_eq!(unbundled, [BundledPacket::Payload(99)]);
}

fn bundle_codec() -> StreamCodec<BundledPacket> {
    StreamCodec::new(
        |input| input.read_var_i32().map(BundledPacket::Payload),
        |output, packet| match packet {
            BundledPacket::Payload(value) => {
                output.write_var_i32(*value);
                Ok(())
            }
            _ => Err(NetworkError::Invalid("expected bundle child packet")),
        },
    )
}

#[test]
fn protocol_builder_modifiers_and_bundle_registration() {
    let unbound = protocol::context_clientbound_protocol(ConnectionProtocol::Play, |builder| {
        builder
            .with_bundle_packet(bundler_info())
            .add_modified_packet(ITEM, bundle_codec(), |original, bias: &i32| {
                let bias = *bias;
                let decoder = original.clone();
                StreamCodec::new(
                    move |input| match decoder.decode(input)? {
                        BundledPacket::Payload(value) => {
                            Ok(BundledPacket::Payload(value.wrapping_add(bias)))
                        }
                        _ => Err(NetworkError::Invalid("expected modified packet")),
                    },
                    move |output, value| match value {
                        BundledPacket::Payload(n) => {
                            original.encode(output, &BundledPacket::Payload(n.wrapping_sub(bias)))
                        }
                        _ => Err(NetworkError::Invalid("expected modified packet")),
                    },
                )
            });
    });
    let mut details = Vec::new();
    unbound
        .details()
        .list_packets(|packet, id| details.push((packet, id)));
    assert_eq!(details, [(DELIMITER, 0), (ITEM, 1)]);
    let bound = unbound.bind(None, &7).unwrap();
    assert_eq!(bound.bundler_info().unwrap().bundle_type(), BUNDLE);
    let decoder = PacketDecoder::new(bound);
    assert_eq!(
        decoder.decode(&[0], |_, _, _| {}).unwrap(),
        BundledPacket::Delimiter
    );
    assert_eq!(
        decoder.decode(&[1, 2], |_, _, _| {}).unwrap(),
        BundledPacket::Payload(9)
    );
    let encoder = PacketEncoder::new(unbound.bind(None, &8).unwrap());
    assert_eq!(
        encoder
            .encode(&BundledPacket::Payload(9), |_, _, _| {})
            .unwrap(),
        [1, 1]
    );
    let mut wrong_flow = ProtocolInfoBuilder::<BundledPacket>::new(
        ConnectionProtocol::Play,
        PacketFlow::Serverbound,
    );
    wrong_flow.add_packet(ITEM, bundle_codec());
    assert!(matches!(
        wrong_flow.build(None, &()),
        Err(NetworkError::WrongFlow(ITEM))
    ));
}

#[derive(Clone, Debug, PartialEq)]
struct TerminalPacket(PacketType);

impl Packet for TerminalPacket {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata {
            terminal: true,
            ..PacketMetadata::new(self.0)
        }
    }
}

#[test]
fn pipeline_swaps_and_reconfiguration() {
    let client = PacketFlow::Clientbound;
    let server = client.opposite();
    let terminal = |flow| PacketType::new(flow, "minecraft:finish_configuration");
    let protocol = |flow| {
        let mut builder = ProtocolInfoBuilder::new(ConnectionProtocol::Configuration, flow);
        builder.add_packet(
            terminal(flow),
            StreamCodec::unit(TerminalPacket(terminal(flow))),
        );
        builder.build(None, &()).unwrap()
    };
    let mut pipeline = UnconfiguredPipelineHandler::<TerminalPacket, TerminalPacket>::new(client);
    assert!(matches!(
        pipeline.decode(&[0], |_, _, _| {}),
        Err(NetworkError::Unconfigured(PacketFlow::Clientbound))
    ));
    assert!(matches!(
        pipeline.encode(&TerminalPacket(terminal(server)), |_, _, _| {}),
        Err(NetworkError::Unconfigured(PacketFlow::Serverbound))
    ));
    ConfigurationTask::inbound(protocol(client))
        .and_then(ConfigurationTask::outbound(protocol(server)))
        .run(&mut pipeline)
        .unwrap();
    assert_eq!(pipeline.inbound_handler_name(), HandlerNames::DECODER);
    assert_eq!(pipeline.outbound_handler_name(), HandlerNames::ENCODER);
    assert!(matches!(
        pipeline.decode(&[0, 99], |_, _, _| {}),
        Err(NetworkError::TrailingBytes { count: 1, .. })
    ));
    assert!(pipeline.auto_read());
    assert_eq!(
        pipeline
            .decode(&[0], |id, metadata, len| {
                assert_eq!(id, ConnectionProtocol::Configuration);
                assert_eq!(metadata.packet_type, terminal(client));
                assert_eq!(len, 1);
            })
            .unwrap(),
        TerminalPacket(terminal(client))
    );
    assert!(!pipeline.auto_read());
    assert_eq!(
        pipeline.inbound_handler_name(),
        HandlerNames::INBOUND_CONFIG
    );
    assert_eq!(
        pipeline
            .encode(&TerminalPacket(terminal(server)), |_, _, _| {})
            .unwrap(),
        [0]
    );
    assert_eq!(
        pipeline.outbound_handler_name(),
        HandlerNames::OUTBOUND_CONFIG
    );
    pipeline.setup_inbound_protocol(protocol(client)).unwrap();
    assert!(pipeline.auto_read());
}

#[test]
fn erased_wire_packet_registration() {
    let mut builder = ProtocolInfoBuilder::<Box<dyn Packet>>::new(
        ConnectionProtocol::Configuration,
        PacketFlow::Clientbound,
    );
    builder
        .add_wire_packet::<ClientboundResetChatPacket>()
        .add_wire_packet::<ClientboundDisconnectPacket>();
    let unbound = builder.build_unbound_with_context(());
    let decoder = PacketDecoder::new(unbound.bind(None).unwrap());
    let decoder_packet = decoder.decode(&[0], |_, _, _| {}).unwrap();
    assert!((decoder_packet.as_ref() as &dyn Any).is::<ClientboundResetChatPacket>());
    let encoder = PacketEncoder::new(unbound.bind(None).unwrap());
    let packet: Box<dyn Packet> = Box::new(ClientboundDisconnectPacket {
        reason: Component::literal("Bye"),
    });
    assert_eq!(
        encoder.encode(&packet, |_, _, _| {}).unwrap(),
        hex("01080003427965")
    );
}

struct TestListener {
    accepting: bool,
    packets: Vec<i32>,
}

impl PacketListener for TestListener {
    fn flow(&self) -> PacketFlow {
        PacketFlow::Serverbound
    }
    fn protocol(&self) -> ConnectionProtocol {
        ConnectionProtocol::Login
    }
    fn on_disconnect(&mut self, _: DisconnectionDetails) {
        self.accepting = false;
    }
    fn is_accepting_messages(&self) -> bool {
        self.accepting
    }
    fn fill_listener_specific_crash_details(&self, report: &mut PacketCrashReport) {
        report
            .listener_details
            .push(("listener".into(), "test".into()));
    }
}

#[test]
fn packet_processor_fifo_close_guard_report_and_thread_route() {
    let listener = Arc::new(Mutex::new(TestListener {
        accepting: true,
        packets: Vec::new(),
    }));
    let processor = PacketProcessor::new(thread::current().id());
    let meta = PacketMetadata::new(LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER);
    let task = |value| {
        ListenerAndPacket::new(listener.clone(), meta, move |listener| {
            listener.packets.push(value);
            Ok(())
        })
    };

    assert!(processor.is_same_thread());
    assert!(processor.schedule_if_possible(task(1)).unwrap());
    assert!(!processor.schedule_if_possible(task(2)).unwrap());
    assert_eq!(processor.peek().unwrap().unwrap().packet, meta);
    assert!(processor.execute_single_packet().unwrap());
    assert_eq!(listener.lock().unwrap().packets, [1]);
    processor.process_queued_packets().unwrap();
    assert_eq!(listener.lock().unwrap().packets, [1, 2]);
    assert!(!processor.has_packets().unwrap());

    let notified = AtomicBool::new(false);
    assert!(matches!(
        PacketUtils::ensure_running_on_same_thread(
            false,
            ConnectionProtocol::Login,
            None,
            &processor,
            || task(3),
            || notified.store(true, Ordering::Relaxed),
        ),
        Err(NetworkError::WrongThread)
    ));
    assert!(notified.load(Ordering::Relaxed));
    processor.process_queued_packets().unwrap();
    assert_eq!(listener.lock().unwrap().packets, [1, 2, 3]);
    assert!(
        PacketUtils::ensure_running_on_same_thread(
            true,
            ConnectionProtocol::Status,
            None,
            &processor,
            || panic!("no scheduling required"),
            || {},
        )
        .is_ok()
    );
    assert!(matches!(
        PacketUtils::ensure_running_on_same_thread(
            false,
            ConnectionProtocol::Status,
            None,
            &processor,
            || task(4),
            || {},
        ),
        Err(NetworkError::UnsupportedScheduling)
    ));

    processor
        .schedule_if_possible(ListenerAndPacket::new(listener.clone(), meta, |_| {
            Err(NetworkError::Invalid("bad packet"))
        }))
        .unwrap();
    let Err(NetworkError::Reported(report)) = processor.execute_single_packet() else {
        panic!("expected reported error")
    };
    assert_eq!(report.packet, Some(meta));
    assert_eq!(report.protocol, ConnectionProtocol::Login);
    assert_eq!(report.flow, PacketFlow::Serverbound);
    assert_eq!(
        report.listener_details,
        [("listener".into(), "test".into())]
    );
    listener
        .lock()
        .unwrap()
        .on_disconnect(DisconnectionDetails::new(Component::literal("closed")));
    processor.schedule_if_possible(task(4)).unwrap();
    assert!(processor.execute_single_packet().unwrap());
    assert_eq!(listener.lock().unwrap().packets, [1, 2, 3]);

    processor.schedule_if_possible(task(5)).unwrap();
    processor.close().unwrap();
    assert!(processor.is_closed().unwrap());
    assert!(processor.has_packets().unwrap());
    assert!(processor.peek().unwrap().is_none());
    assert!(!processor.execute_single_packet().unwrap());
    assert!(matches!(
        processor.schedule_if_possible(task(6)),
        Err(NetworkError::ProcessorClosed)
    ));
}

#[test]
fn packet_processor_reports_poisoned_listener() {
    let listener = Arc::new(Mutex::new(TestListener {
        accepting: true,
        packets: Vec::new(),
    }));
    let poison = listener.clone();
    assert!(
        thread::spawn(move || {
            let _guard = poison.lock().unwrap();
            panic!("poison a test listener");
        })
        .join()
        .is_err()
    );
    let packet = PacketMetadata::new(LoginPacketTypes::SERVERBOUND_HELLO);
    let task = ListenerAndPacket::new(listener, packet, |_| Ok(()));
    assert!(matches!(task.handle(), Err(NetworkError::Poisoned)));
}

#[test]
fn bandwidth_monitor_local_frames_and_wrapping_counter() {
    let samples = Arc::new(Mutex::new(Vec::new()));
    let logger = samples.clone();
    let monitor = BandwidthDebugMonitor::new(move |sample| logger.lock().unwrap().push(sample));
    let decoder = MonitoredLocalFrameDecoder::new(&monitor);
    let frame = HiddenByteBuf::pack(vec![1, 2, 3]);
    let retained = frame.clone();
    assert_eq!(retained.ref_count(), 2);
    assert_eq!(&*decoder.decode_hidden(frame), [1, 2, 3]);
    assert_eq!(retained.ref_count(), 1);
    monitor.on_receive(2);
    assert_eq!(monitor.tick(), 5);
    assert_eq!(monitor.tick(), 0);
    monitor.on_receive(i32::MAX);
    monitor.on_receive(1);
    assert_eq!(monitor.tick(), i32::MIN);
    assert_eq!(*samples.lock().unwrap(), [5, 0, i64::from(i32::MIN)]);
}

#[test]
fn receive_rate_kick_and_send_callbacks() {
    let mut rate = RateKickingConnection::new(2);
    let disconnected = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..8 {
        rate.on_receive();
    }
    assert!(rate.tick_second(|_| panic!("limit is exclusive")).is_none());
    assert_eq!(rate.average_received_packets(), 2.0);
    for _ in 0..3 {
        rate.on_receive();
    }
    let observed = disconnected.clone();
    let kick = rate
        .tick_second(move |reason| observed.lock().unwrap().push(reason))
        .unwrap();
    assert_eq!(rate.average_received_packets(), 2.25);
    assert!(rate.is_read_only());
    assert!(disconnected.lock().unwrap().is_empty());
    assert!(matches!(
        kick.completion
            .complete(Err(NetworkError::Invalid("send failed"))),
        SendCompletion::FireException(_)
    ));
    assert_eq!(*disconnected.lock().unwrap(), [kick.packet.reason]);
    assert!(matches!(
        PacketSendListener::exceptionally_send(|| Some(42))
            .complete(Err(NetworkError::Invalid("fallback"))),
        SendCompletion::SendFallback(42)
    ));
    assert!(matches!(
        PacketSendListener::<i32>::exceptionally_send(|| None)
            .complete(Err(NetworkError::Invalid("fallback"))),
        SendCompletion::FireException(_)
    ));
    assert!(matches!(
        PacketSendListener::<i32>::exceptionally_send(|| panic!("sent")).complete(Ok(())),
        SendCompletion::Sent
    ));
}

#[test]
fn syncher_accessor_identity_copy_and_codec() {
    let codec = StreamCodec::new(
        |input| input.read_i32(),
        |out, value| {
            out.write_i32(*value);
            Ok(())
        },
    );
    let serializer = EntityDataSerializer::for_value_type(codec.clone());
    let transforming = EntityDataSerializer::new(codec, |value| value + 1);
    let first = serializer.create_accessor(17);
    let other = transforming.create_accessor(17);
    assert!(first == other);
    assert_eq!(first.to_string(), "<entity data: 17>");
    assert_eq!(serializer.copy(20), 20);
    assert_eq!(transforming.copy(20), 21);
    let mut bytes = Vec::new();
    first
        .serializer
        .codec()
        .encode(&mut PacketWriter::new(&mut bytes), &99)
        .unwrap();
    assert_eq!(
        other
            .serializer
            .codec()
            .decode(&mut PacketReader::new(&bytes))
            .unwrap(),
        99
    );
}

#[test]
fn packet_type_constants_and_phase_ids() {
    const PHASES: [ConnectionProtocol; 5] = [
        ConnectionProtocol::Handshaking,
        ConnectionProtocol::Status,
        ConnectionProtocol::Login,
        ConnectionProtocol::Configuration,
        ConnectionProtocol::Play,
    ];
    let suites = [
        CommonPacketTypes::ALL,
        ConfigurationPacketTypes::ALL,
        CookiePacketTypes::ALL,
        HandshakePacketTypes::ALL,
        LoginPacketTypes::ALL,
        PingPacketTypes::ALL,
        StatusPacketTypes::ALL,
    ];
    let mut unique = HashSet::new();
    for packet in suites.into_iter().flatten() {
        assert!(unique.insert(*packet), "{packet}");
        assert_eq!(id(packet.id).as_str(), packet.id);
        assert_eq!(
            packet.to_string(),
            format!("{}/{}", packet.flow.id(), packet.id)
        );
        let mut registered = false;
        for phase in PHASES {
            if let Some(number) = packet.network_id(phase) {
                registered = true;
                assert_eq!(
                    PacketType::from_network_id(phase, packet.flow, number),
                    Some(*packet)
                );
            }
        }
        assert!(registered, "{packet}");
    }
    assert_eq!(unique.len(), 45);
    assert_eq!(
        HandshakePacketTypes::SERVERBOUND_CLIENT_INTENTION.id,
        "minecraft:intention"
    );
    assert_eq!(
        HandshakePacketTypes::CLIENT_INTENTION.network_id(ConnectionProtocol::Handshaking),
        Some(0)
    );
    assert_eq!(
        PingPacketTypes::CLIENTBOUND_PONG_RESPONSE.network_id(ConnectionProtocol::Status),
        Some(1)
    );
    assert_eq!(
        PingPacketTypes::SERVERBOUND_PING_REQUEST.network_id(ConnectionProtocol::Status),
        Some(1)
    );
    assert_eq!(
        CookiePacketTypes::CLIENTBOUND_COOKIE_REQUEST.network_id(ConnectionProtocol::Login),
        Some(5)
    );
    assert_eq!(
        CookiePacketTypes::SERVERBOUND_COOKIE_RESPONSE.network_id(ConnectionProtocol::Login),
        Some(4)
    );
    assert_eq!(
        LoginPacketTypes::CLIENTBOUND_CUSTOM_QUERY.network_id(ConnectionProtocol::Login),
        Some(4)
    );
    assert_eq!(
        LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER.network_id(ConnectionProtocol::Login),
        Some(2)
    );
    assert_eq!(
        CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG.network_id(ConnectionProtocol::Configuration),
        Some(18)
    );
    assert_eq!(
        CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG.network_id(ConnectionProtocol::Play),
        Some(142)
    );
    assert_eq!(
        ConfigurationPacketTypes::CLIENTBOUND_RESET_CHAT
            .network_id(ConnectionProtocol::Configuration),
        Some(6)
    );
    assert_eq!(
        ConfigurationPacketTypes::CLIENTBOUND_UPDATE_ENABLED_FEATURES
            .network_id(ConnectionProtocol::Configuration),
        Some(13)
    );
    assert_eq!(
        CommonPacketTypes::CLIENTBOUND_UPDATE_TAGS.network_id(ConnectionProtocol::Configuration),
        Some(14)
    );
    assert_eq!(
        CommonPacketTypes::CLIENTBOUND_DISCONNECT.network_id(ConnectionProtocol::Configuration),
        Some(2)
    );
    assert_eq!(
        PacketType::from_network_id(ConnectionProtocol::Login, PacketFlow::Serverbound, -1),
        None
    );
    assert_eq!(
        PHASES
            .into_iter()
            .flat_map(|phase| [PacketFlow::Serverbound, PacketFlow::Clientbound]
                .map(move |flow| packet_types(phase, flow).len()))
            .sum::<usize>(),
        47
    );
}

#[test]
fn phase_builder_uses_canvas_packet_ids() {
    let spec = protocol::non_game_protocol(
        ConnectionProtocol::Configuration,
        PacketFlow::Clientbound,
        |_| None,
    )
    .unwrap();
    let encoder = PacketEncoder::new(spec.bind(None).unwrap());
    let decoder = PacketDecoder::new(spec.bind(None).unwrap());
    let fixtures: [(Box<dyn Packet>, &str); 4] = [
        (Box::new(ClientboundClearDialogPacket::INSTANCE), "12"),
        (Box::new(ClientboundResetChatPacket::INSTANCE), "06"),
        (
            Box::new(ClientboundDisconnectPacket {
                reason: Component::literal("Bye"),
            }),
            "02080003427965",
        ),
        (
            Box::new(payload::CustomPayloadPacket::clientbound(Box::new(
                payload::BrandPayload("test".into()),
            ))),
            "010f6d696e6563726166743a6272616e640474657374",
        ),
    ];
    for (packet, wire) in fixtures {
        let encoded = encoder.encode(&packet, |_, _, _| {}).unwrap();
        assert_eq!(encoded, hex(wire));
        let decoded = decoder.decode(&encoded, |_, _, _| {}).unwrap();
        assert_eq!(decoded.metadata(), packet.metadata());
        assert_eq!(encoder.encode(&decoded, |_, _, _| {}).unwrap(), encoded);
    }
    assert!(matches!(
        decoder.decode(&[0], |_, _, _| {}),
        Err(NetworkError::Codec { .. })
    ));
    assert!(matches!(
        decoder.decode(&[21], |_, _, _| {}),
        Err(NetworkError::UnknownPacketId(21))
    ));
    let login =
        protocol::non_game_protocol(ConnectionProtocol::Login, PacketFlow::Serverbound, |_| None)
            .unwrap();
    let decoder = PacketDecoder::new(login.bind(None).unwrap());
    let packet = decoder
        .decode(&hex("02ac0201010203"), |_, _, _| {})
        .unwrap();
    assert_eq!(
        (packet.as_ref() as &dyn Any).downcast_ref::<ServerboundCustomQueryAnswerPacket>(),
        Some(&ServerboundCustomQueryAnswerPacket {
            transaction_id: 300,
            payload: Some(QueryAnswerPayload {
                bytes: vec![1, 2, 3]
            }),
        })
    );
}

#[test]
fn codec_depth_inherited_by_registry_child_and_reset_after_error() {
    let decorated = RegistryFriendlyByteBuf::decorator(&TestRegistry);
    let mut input = decorated.reader(&[0]);
    assert!(matches!(
        input.track_codec_depth(|input| {
            for _ in 0..64 {
                input.increase_codec_depth()?;
            }
            input.child(1)?.increase_codec_depth()
        }),
        Err(NetworkError::Limit { max: 64, .. })
    ));
    assert!(input.increase_codec_depth().is_ok());
    let empty = StreamCodec::unit(()).increase_depth();
    let nested = (0..64)
        .fold(empty, |codec, _| codec.increase_depth())
        .track_depth();
    assert!(nested.decode(&mut PacketReader::new(&[])).is_err());
}

#[test]
fn deeply_nested_disconnect_uses_component_depth_limits() {
    // The anonymous root contains a list of one list at each level.
    let mut bytes = vec![9];
    for _ in 0..510 {
        bytes.extend_from_slice(&[9, 0, 0, 0, 1]);
    }
    bytes.extend_from_slice(&[8, 0, 0, 0, 1, 0, 1, b'x']);
    assert_eq!(
        ClientboundDisconnectPacket::read(&mut PacketReader::new(&bytes))
            .unwrap()
            .reason,
        Component::literal("x")
    );
    bytes.splice(1..1, [9, 0, 0, 0, 1].repeat(3));
    assert!(ClientboundDisconnectPacket::read(&mut PacketReader::new(&bytes)).is_err());
}

#[test]
fn deeply_nested_disconnect_encodes_with_shared_component_codec() {
    let mut reason = Component::literal("leaf");
    for _ in 0..220 {
        let mut parent = Component::literal("parent");
        parent.siblings.push(reason);
        reason = parent;
    }
    let bytes = encode(&ClientboundDisconnectPacket { reason });
    let decoded = ClientboundDisconnectPacket::read(&mut PacketReader::new(&bytes)).unwrap();
    let mut child = &decoded.reason;
    for _ in 0..220 {
        assert_eq!(child.siblings.len(), 1);
        child = &child.siblings[0];
    }
    assert_eq!(*child, Component::literal("leaf"));
}

#[derive(Clone, Copy)]
struct LargePacket {
    len: usize,
    skippable: bool,
    fallback: bool,
}

impl Packet for LargePacket {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata {
            terminal: true,
            skippable: self.skippable,
            large_packet_fallback: self.fallback,
            ..PacketMetadata::new(ITEM)
        }
    }
}

#[test]
fn packet_encoder_limits_and_terminal_failure_order() {
    let setup = || {
        let mut builder = ProtocolInfoBuilder::<LargePacket>::new(
            ConnectionProtocol::Play,
            PacketFlow::Clientbound,
        );
        builder.add_packet(
            ITEM,
            StreamCodec::new(
                |_| Err(NetworkError::Invalid("outbound packet")),
                |output, value: &LargePacket| {
                    if value.len > 0 {
                        output.write_bytes(&vec![0; value.len]);
                        Ok(())
                    } else {
                        Err(NetworkError::Invalid("encoding failed"))
                    }
                },
            ),
        );
        builder.build(None, &()).unwrap()
    };
    let mut pipeline =
        UnconfiguredPipelineHandler::<LargePacket, LargePacket>::new(PacketFlow::Serverbound);
    pipeline.setup_outbound_protocol(setup()).unwrap();
    let max = PacketEncoder::<LargePacket>::MAX_PACKET_SIZE;
    let frame = PacketEncoder::<LargePacket>::MAX_FINAL_PACKET_SIZE;
    for (length, fallback) in [(max + 1, false), (frame + 1, true)] {
        let packet = LargePacket {
            len: length - 1,
            skippable: true,
            fallback,
        };
        let mut profiled = 0;
        let error = pipeline
            .encode(&packet, |_, _, bytes| profiled = bytes)
            .unwrap_err();
        assert!(
            matches!(error, NetworkError::PacketTooLarge { packet: ITEM, length: measured } if measured == length)
        );
        assert_eq!(profiled, length);
        assert_eq!(pipeline.outbound_handler_name(), HandlerNames::ENCODER);
    }
    let packet = LargePacket {
        len: 0,
        skippable: true,
        fallback: false,
    };
    assert!(matches!(
        pipeline.encode(&packet, |_, _, _| panic!("failed encode")),
        Err(NetworkError::SkipPacketEncoder(_))
    ));
    assert_eq!(
        pipeline.outbound_handler_name(),
        HandlerNames::OUTBOUND_CONFIG
    );
    let packet = LargePacket {
        len: frame - 1,
        skippable: false,
        fallback: true,
    };
    pipeline.setup_outbound_protocol(setup()).unwrap();
    assert_eq!(pipeline.encode(&packet, |_, _, _| {}).unwrap().len(), frame);
}
