use super::*;
use std::{collections::BTreeMap, num::NonZeroU32};

fn key(value: &str) -> Key {
    Key::parse(value).unwrap()
}

#[test]
fn packed_storage_uses_big_endian_longs_with_low_bits_first_and_padding() {
    use antixray::*;
    let mut bytes = [0xff; 18];
    let mut writer = BitStorageWriter::new(&mut bytes, 5, 1).unwrap();
    for value in 0..12 {
        if value == 3 {
            writer.skip().unwrap();
        } else {
            writer.write(value).unwrap();
        }
    }
    writer.write(37).unwrap();
    writer.flush().unwrap();
    assert_eq!(
        bytes,
        [
            0xff, 0xf5, 0xa9, 0x28, 0x39, 0x8a, 0x4f, 0x88, 0x20, 0xff, 0xff, 0xff, 0xff, 0xff,
            0xff, 0xff, 0xe5, 0xff
        ]
    );
    let mut reader = BitStorageReader::new(&bytes, 5, 1).unwrap();
    for value in 0..13 {
        assert_eq!(
            reader.read(),
            Ok(match value {
                3 => 31,
                12 => 5,
                _ => value,
            })
        );
    }
    assert_eq!(
        BitStorageReader::new(&[], 0, usize::MAX).unwrap().read(),
        Ok(0)
    );
    assert_eq!(
        BitStorageReader::new(&[], 4, usize::MAX).unwrap().read(),
        Err(Error::Truncated)
    );
    assert!(matches!(
        BitStorageReader::new(&bytes, 33, 0),
        Err(Error::BitWidth)
    ));
}

fn controller(
    mode: antixray::EngineMode,
    radius: i32,
) -> antixray::ChunkPacketBlockControllerAntiXray {
    use antixray::*;
    let hidden = [
        BlockKind {
            default: 3,
            states: &[3],
            air: false,
            entity_block: false,
        },
        BlockKind {
            default: 4,
            states: &[4],
            air: false,
            entity_block: false,
        },
        BlockKind {
            default: 4,
            states: &[4],
            air: false,
            entity_block: false,
        },
        BlockKind {
            default: 7,
            states: &[7],
            air: false,
            entity_block: true,
        },
    ];
    let replacement = [BlockKind {
        default: 1,
        states: &[1],
        air: false,
        entity_block: false,
    }];
    let physics = (1..=7).map(|id| StatePhysics {
        id,
        redstone_conductor: true,
        excluded_conductor: id == 7,
        stationary_lava: false,
    });
    ChunkPacketBlockControllerAntiXray::new(
        AntiXrayConfig {
            mode,
            max_block_height: 31,
            update_radius: radius,
            use_permission: true,
            lava_obscures: false,
            hidden: &hidden,
            replacement: &replacement,
            hide_presets: HidePresets {
                stone: 1,
                deepslate: 2,
                netherrack: 5,
                end_stone: 6,
            },
            diamond_ore: 3,
        },
        physics,
    )
}

// Golden checksums were produced by the pinned Java layer loop with a fixed seed.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 };
        }
    }
    !crc
}

fn index(x: usize, y: usize, z: usize) -> usize {
    y * 256 + z * 16 + x
}

fn packet(
    sections: &[&antixray::Section],
    palette: antixray::Palette,
) -> antixray::ChunkPacketInfo {
    use antixray::*;
    let mut buffer = vec![0; 2048 * sections.len()];
    let mut metadata = Vec::new();
    for (n, section) in sections.iter().enumerate() {
        let offset = 2048 * n;
        let mut writer = BitStorageWriter::new(&mut buffer, 4, offset).unwrap();
        for &state in section.iter() {
            let id = match &palette {
                Palette::Global => state,
                Palette::Local(values) => values.iter().position(|v| *v == state).unwrap() as u32,
            };
            writer.write(id).unwrap();
        }
        writer.flush().unwrap();
        metadata.push(Some(SectionPacket {
            bits: 4,
            offset,
            palette: palette.clone(),
            has_presets: true,
        }));
    }
    ChunkPacketInfo {
        min_section_y: -1,
        sections: metadata,
        buffer,
    }
}

fn unpack(packet: &antixray::ChunkPacketInfo, n: usize) -> Vec<u32> {
    use antixray::*;
    let meta = packet.sections[n].as_ref().unwrap();
    let mut reader = BitStorageReader::new(&packet.buffer, meta.bits, meta.offset).unwrap();
    (0..SECTION_VOLUME)
        .map(|_| {
            let value = reader.read().unwrap();
            match &meta.palette {
                Palette::Global => value,
                Palette::Local(entries) => entries[value as usize],
            }
        })
        .collect()
}

#[test]
fn hide_mode_respects_local_palettes_neighbors_vertical_boundaries_and_height() {
    use antixray::*;
    let ctl = controller(EngineMode::Hide, 2);
    assert_eq!(
        ctl.preset_states(Environment::Overworld, -1),
        Some(&[2][..])
    );
    assert_eq!(ctl.preset_states(Environment::Overworld, 0), Some(&[1][..]));
    assert_eq!(ctl.preset_states(Environment::Nether, 0), Some(&[5][..]));
    assert_eq!(ctl.preset_states(Environment::End, 0), Some(&[6][..]));
    assert_eq!(ctl.preset_states(Environment::Overworld, 1), None);
    assert!(!ctl.should_modify(true));
    let mut dirt = [3; SECTION_VOLUME];
    dirt[index(8, 8, 8)] = 0;
    let solid = [3; SECTION_VOLUME];
    let mut chunk = packet(
        &[&dirt, &solid, &solid],
        Palette::Local(vec![4, 3, 0, 2, 1]),
    );
    let world = ChunkSnapshot {
        center: &[Some(&dirt), Some(&solid), Some(&solid)],
        east: &[Some(&solid); 3],
        ..Default::default()
    };
    ctl.obfuscate(&mut chunk, &world, Environment::Overworld, NonZeroU32::MIN)
        .unwrap();
    let first = unpack(&chunk, 0);
    assert_eq!(first[index(7, 8, 8)], 3);
    assert_eq!(first[index(8, 7, 8)], 3);
    assert_eq!(first[index(8, 9, 8)], 3);
    assert_eq!(first[index(8, 8, 8)], 0);
    assert_eq!(first[index(6, 8, 8)], 2);
    assert_eq!(first[index(0, 8, 8)], 3);
    assert_eq!(first[index(15, 8, 8)], 2);
    assert_eq!(first[index(7, 0, 8)], 3);
    assert_eq!(first[index(7, 15, 8)], 2);
    let second = unpack(&chunk, 1);
    assert_eq!(second[index(7, 0, 8)], 1);
    assert_eq!(second[index(7, 15, 8)], 1);
    assert_eq!(unpack(&chunk, 2), solid);
    assert_eq!(crc32(&chunk.buffer), 0xb5af_2c2f);
}

#[test]
fn random_modes_use_weighted_block_draws_and_one_draw_per_layer() {
    use antixray::*;
    let stone = [1; SECTION_VOLUME];
    for mode in [EngineMode::Obfuscate, EngineMode::ObfuscateLayer] {
        let ctl = controller(mode, 1);
        assert_eq!(
            ctl.preset_states(Environment::Overworld, 0),
            Some(&[3, 4][..])
        );
        let mut chunk = packet(&[&stone], Palette::Global);
        let world = ChunkSnapshot {
            center: &[Some(&stone)],
            ..Default::default()
        };
        ctl.obfuscate(
            &mut chunk,
            &world,
            Environment::Overworld,
            NonZeroU32::new(0x1234_abcd).unwrap(),
        )
        .unwrap();
        let blocks = unpack(&chunk, 0);
        let checksum = if mode == EngineMode::Obfuscate {
            0xc336_cd11
        } else {
            0xb2a4_01ef
        };
        assert_eq!(crc32(&chunk.buffer), checksum);
        let row = |y| (1..15).map(|x| blocks[index(x, y, 1)]).collect::<Vec<_>>();
        assert_eq!(row(0), [1; 14]);
        assert_eq!(row(15), [1; 14]);
        match mode {
            EngineMode::Obfuscate => assert_eq!(&row(1)[..8], [4, 3, 3, 4, 4, 4, 3, 3]),
            EngineMode::ObfuscateLayer => {
                assert_eq!(row(1), [3; 14]);
                assert_eq!(row(2), [3; 14]);
                for y in 1..15 {
                    assert!(row(y).iter().all(|&id| id == row(y)[0]));
                }
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn malformed_antixray_metadata_preserves_the_packet() {
    use antixray::*;
    let blocks = [3; SECTION_VOLUME];
    let mut chunk = packet(&[&blocks, &blocks], Palette::Local(vec![3, 2, 1]));
    chunk.sections[1].as_mut().unwrap().offset = 0;
    let before = chunk.buffer.clone();
    assert_eq!(
        controller(EngineMode::Hide, 1).obfuscate(
            &mut chunk,
            &ChunkSnapshot::default(),
            Environment::Overworld,
            NonZeroU32::MIN
        ),
        Err(Error::OverlappingSections)
    );
    assert_eq!(chunk.buffer, before);
}

#[test]
fn anti_xray_reveals_only_loaded_candidates_in_paper_order() {
    use antixray::*;
    use util::BlockPos;
    struct World(Vec<BlockPos>);
    impl RevealHost for World {
        fn loaded_block(&self, pos: BlockPos) -> Option<StateId> {
            (pos.x >= -1).then_some(3)
        }
        fn block_changed(&mut self, pos: BlockPos) {
            self.0.push(pos);
        }
    }
    let ctl = controller(EngineMode::Hide, 3);
    let mut world = World(Vec::new());
    ctl.on_block_change(&mut world, BlockPos::new(0, 19, 0), Some(3), 0);
    assert!(world.0.is_empty());
    ctl.on_block_change(&mut world, BlockPos::new(0, 17, 0), Some(3), 0);
    assert_eq!(world.0.len(), 23);
    assert_eq!(
        world.0[..5],
        [
            BlockPos::new(-1, 17, 0),
            BlockPos::new(-1, 16, 0),
            BlockPos::new(-1, 18, 0),
            BlockPos::new(-1, 17, -1),
            BlockPos::new(-1, 17, 1),
        ]
    );
    ctl.on_left_click(&mut world, BlockPos::new(i32::MAX, 0, 0));
}

#[test]
fn datapack_fixed_edges_reload_order_and_canvas_guard() {
    use datapack::*;
    #[derive(Default)]
    struct Host {
        reloads: Vec<Vec<String>>,
        fail: bool,
    }
    impl DatapackHost for Host {
        type Error = &'static str;
        fn discover(&mut self) -> Result<Vec<Pack>, Self::Error> {
            Ok(Vec::new())
        }
        fn reload_plugin_resources(&mut self, enabled: &[String]) -> Result<(), Self::Error> {
            if self.fail {
                return Err("reload");
            }
            self.reloads.push(enabled.to_vec());
            Ok(())
        }
    }
    let pack = |id: &str, position, fixed| Pack {
        id: id.into(),
        title: id.into(),
        description: String::new(),
        position,
        fixed,
        required: false,
        compatibility: Compatibility::Compatible,
        features: vec![],
        source: Source::Plugin,
    };
    let packs = vec![
        pack("bottom", Position::Bottom, true),
        pack("top", Position::Top, true),
        pack("lower", Position::Bottom, false),
        pack("higher", Position::Top, false),
        pack("middle", Position::Top, false),
    ];
    let selected = ["bottom".into(), "middle".into(), "top".into()];
    let mut manager = PaperDatapackManager::new(Runtime::Paper);
    manager.initialize(packs.clone(), &selected).unwrap();
    let mut host = Host::default();
    assert_eq!(manager.set_enabled(&mut host, "lower", true), Ok(true));
    assert_eq!(manager.set_enabled(&mut host, "higher", true), Ok(true));
    assert_eq!(
        manager.enabled(),
        ["bottom", "lower", "middle", "higher", "top"]
    );
    assert_eq!(manager.set_enabled(&mut host, "higher", true), Ok(false));
    host.fail = true;
    assert_eq!(
        manager.set_enabled(&mut host, "lower", false),
        Err(Error::Host("reload"))
    );
    assert!(manager.get_pack("lower").unwrap().enabled);
    host.fail = false;
    assert_eq!(manager.set_enabled(&mut host, "lower", false), Ok(true));
    assert_eq!(host.reloads.len(), 3);
    let mut canvas = PaperDatapackManager::new(Runtime::Canvas);
    canvas.initialize(packs, &selected).unwrap();
    assert_eq!(
        canvas.set_enabled(&mut host, "missing", false),
        Err(Error::RegionThreading)
    );
    for name in ["..", "con", "com9.foo", "pack.", "x/y", "UPPER"] {
        assert!(!valid_pack_segment(name));
    }
    assert!(valid_pack_segment("pack-1.2"));
}

#[test]
fn connection_cookies_are_fifo_per_key_and_survive_configuration_transitions() {
    use connection::*;
    #[derive(Default)]
    struct Host(Vec<Outbound>, Vec<Event>);
    impl ConnectionHost for Host {
        fn send(&mut self, _: ConnectionHandle, packet: Outbound) {
            self.0.push(packet);
        }
        fn event(&mut self, _: ConnectionHandle, event: Event) {
            self.1.push(event);
        }
    }
    let mut host = Host::default();
    let profile = profile::PaperPlayerProfile::new(Some([1; 16]), Some("Player".into())).unwrap();
    let mut connection = Connection::new(ConnectionHandle(0), Some(profile.clone()));
    let first = connection
        .retrieve_cookie(&mut host, key("test:cookie"))
        .unwrap();
    let second = connection
        .retrieve_cookie(&mut host, key("test:cookie"))
        .unwrap();
    let other = connection
        .retrieve_cookie(&mut host, key("test:other"))
        .unwrap();
    assert_eq!(
        connection.begin_configuration(profile.clone(), false),
        Err(Error::PendingTask)
    );
    assert_eq!(
        connection.receive_cookie(&mut host, &key("test:missing"), None),
        Err(Error::UnknownCookie)
    );
    connection
        .receive_cookie(&mut host, &key("test:other"), Some(vec![]))
        .unwrap();
    connection
        .receive_cookie(&mut host, &key("test:cookie"), Some(vec![32]))
        .unwrap();
    connection
        .receive_cookie(&mut host, &key("test:cookie"), None)
        .unwrap();
    assert_eq!(
        host.1,
        [
            Event::CookieResponse(other, Some(vec![])),
            Event::CookieResponse(first, Some(vec![32])),
            Event::CookieResponse(second, None)
        ]
    );
    connection.begin_configuration(profile, false).unwrap();
    connection
        .start_configuration_task(&mut host, true)
        .unwrap();
    assert_eq!(connection.enter_play(), Err(Error::PendingTask));
    connection.finish_configuration_task().unwrap();
    connection.enter_play().unwrap();
    connection.reenter_configuration().unwrap();
    assert_eq!(
        connection.send_common(
            &mut host,
            Outbound::StoreCookie(key("x"), vec![0; MAX_COOKIE_BYTES + 1])
        ),
        Err(Error::TooLarge)
    );
    let pending = connection.retrieve_cookie(&mut host, key("x")).unwrap();
    connection.disconnect(
        &mut host,
        "closed".into(),
        DisconnectionReason::InvalidCookie,
    );
    assert_eq!(connection.phase(), Phase::Closed);
    assert_eq!(host.1.last(), Some(&Event::CookieCancelled(pending)));
}

#[test]
fn persistent_data_distinguishes_absence_type_errors_and_nested_lists() {
    use persistence::*;
    struct Int;
    impl PersistentDataType for Int {
        type Value = i32;
        fn decode(&self, tag: &Tag) -> Result<i32, Error> {
            match tag {
                Tag::Int(n) => Ok(*n),
                _ => Err(Error::TypeMismatch),
            }
        }
        fn encode(&self, value: i32) -> Tag {
            Tag::Int(value)
        }
        fn matches(&self, tag: &Tag) -> bool {
            matches!(tag, Tag::Int(_))
        }
    }
    let data = BTreeMap::from([
        ("test:int".into(), Tag::Int(42)),
        (
            "test:list".into(),
            Tag::List(vec![Tag::List(vec![Tag::Short(3)])]),
        ),
        ("test:empty".into(), Tag::List(vec![])),
        ("legacy".into(), Tag::String("raw".into())),
    ]);
    let view = PaperPersistentDataContainerView::new(&data);
    let typed = |name| PaperPersistentDataKey {
        key: key(name),
        data_type: Int,
    };
    assert_eq!(view.get(&typed("test:int")), Ok(Some(42)));
    assert!(view.has_type(&typed("test:int")));
    assert_eq!(view.get(&typed("test:list")), Err(Error::TypeMismatch));
    assert_eq!(view.get_or_default(&typed("test:absent"), 3), Ok(3));
    assert_eq!(
        view.primitive_storage_type(&key("test:list")),
        Some(StorageType::List(Box::new(StorageType::List(Box::new(
            StorageType::Short
        )))))
    );
    assert_eq!(view.primitive_storage_type(&key("test:empty")), None);
    assert_eq!(view.keys().count(), 3);
    let mut target = BTreeMap::from([("test:int".into(), Tag::Int(2))]);
    view.copy_to(&mut target, false);
    assert_eq!(target["test:int"], Tag::Int(2));
    view.copy_to(&mut target, true);
    assert_eq!(target, data);
    let data = BTreeMap::from([("x:y".into(), Tag::String("\0💎".into()))]);
    assert_eq!(
        PaperPersistentDataContainerView::new(&data)
            .serialize()
            .unwrap(),
        [
            10, 0, 0, 8, 0, 3, b'x', b':', b'y', 0, 8, 0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb2,
            0x8e, 0
        ]
    );
}

#[test]
fn potion_mix_checks_both_predicates_and_clones_the_result() {
    use potion::*;
    let mix = PaperPotionMix {
        result: String::from("mixed"),
        input: |s: &String| s == "input",
        ingredient: |s: &String| s == "ingredient",
    };
    let input = String::from("input");
    let ingredient = String::from("ingredient");
    assert_eq!(mix.brew(&ingredient, &input), None);
    let mut result = mix.brew(&input, &ingredient).unwrap();
    result.clear();
    assert_eq!(mix.brew(&input, &ingredient).as_deref(), Some("mixed"));
    let effects_in_registry = [42];
    let effects = effects(&key("swift"), true, true, |key| {
        (key.as_str() == "minecraft:strong_swift").then_some(effects_in_registry.as_slice())
    });
    assert_eq!(effects, Ok(&[42][..]));
    let mut brewer = PaperPotionBrewer::new(vec![(key("test:mix"), 1)]);
    assert_eq!(brewer.reset(false, []), Err(PotionError::WrongThread));
    brewer.reset(true, [(key("test:vanilla"), 2)]).unwrap();
    assert_eq!(brewer.recipes(), &[(key("test:vanilla"), 2)]);
}

#[test]
fn profiles_preserve_authentic_textures_until_edited_or_copied_across_identities() {
    use profile::*;
    const SKIN: &str = "https://textures.minecraft.net/texture/a";
    struct Decoder;
    impl TextureDecoder for Decoder {
        fn decode(&self, property: &ProfileProperty) -> Option<Textures> {
            (property.value == "original").then(|| Textures {
                skin: Some(SKIN.to_owned()),
                model: SkinModel::Slim,
                cape: None,
                timestamp: 10,
            })
        }
        fn verify_signature(&self, property: &ProfileProperty) -> bool {
            property.signature.as_deref() == Some("verified")
        }
    }
    let mut profile = PaperPlayerProfile::new(Some([4; 16]), Some("P!ayer".into())).unwrap();
    assert!(PaperPlayerProfile::new(None, Some("bad player".into())).is_err());
    let original = ProfileProperty {
        name: TEXTURES.into(),
        value: "original".into(),
        signature: Some("verified".into()),
    };
    profile.set_property(original.clone()).unwrap();
    assert!(profile.textures_signed(&Decoder));
    profile
        .set_skin(&Decoder, Some(SKIN), SkinModel::Slim)
        .unwrap();
    assert_eq!(profile.property(TEXTURES), Some(&original));
    let mut copy = profile.clone();
    copy.set_id(Some([5; 16]));
    copy.copy_textures_from(Some(&profile), &Decoder).unwrap();
    assert!(!copy.textures_signed(&Decoder));
    assert_eq!(
        copy.property(TEXTURES).unwrap().value,
        "eyJ0ZXh0dXJlcyI6eyJTS0lOIjp7InVybCI6Imh0dHBzOi8vdGV4dHVyZXMubWluZWNyYWZ0Lm5ldC90ZXh0dXJlL2EiLCJtZXRhZGF0YSI6eyJtb2RlbCI6InNsaW0ifX19fQ=="
    );
    assert_eq!(
        profile.set_cape(
            &Decoder,
            Some("https://textures.minecraft.net.example/texture/b")
        ),
        Err(profile::Error::TextureUrl)
    );
    profile
        .set_skin(&Decoder, None, SkinModel::Classic)
        .unwrap();
    assert!(!profile.has_textures());
    for n in 0..MAX_PROPERTIES {
        profile
            .set_property(ProfileProperty {
                name: n.to_string(),
                value: "v".into(),
                signature: None,
            })
            .unwrap();
    }
    assert_eq!(
        profile.set_property(original),
        Err(profile::Error::PropertyLimit)
    );
    assert_eq!(profile.properties().values().count(), MAX_PROPERTIES);
}

#[test]
fn profile_cache_evicts_least_recently_used() {
    use profile::*;
    let mut cache = PaperFilledProfileCache::default();
    for id in 1..4 {
        cache.add(PaperPlayerProfile::new(Some([id; 16]), Some(format!("p{id}"))).unwrap());
    }
    assert!(cache.by_name("p1").is_some());
    assert!(cache.by_name("P1").is_none());
    cache.cleanup(2);
    assert!(cache.by_id([2; 16]).is_none());
    assert!(cache.by_id([1; 16]).is_some());
    assert!(cache.by_id([3; 16]).is_some());
}

#[test]
fn mcutil_coordinates_and_collection_order() {
    use util::*;
    let pos = BlockPos::from_point([-0.01, -4.2, -16.0]).unwrap();
    assert_eq!(pos, BlockPos::new(-1, -5, -16));
    assert!(pos.is_edge_of_chunk());
    let expected = [
        (-1, -1),
        (-2, 0),
        (0, -2),
        (-1, 0),
        (-1, -2),
        (0, 0),
        (-2, -2),
        (0, -1),
        (-2, -1),
    ];
    let chunks = spiral_chunks(pos, 1).unwrap();
    assert_eq!(
        chunks.iter().map(|pos| (pos.x, pos.z)).collect::<Vec<_>>(),
        expected
    );
    assert!(BlockPos::from_point([f64::INFINITY, 0.0, 0.0]).is_none());
    assert_eq!(
        spiral_chunks(BlockPos::new(i32::MAX, 0, 0), 1),
        Err(SpiralError::CoordinateOverflow)
    );
    assert_eq!(distance_squared([1.0, 2.0, 3.0], [4.0, 6.0, 3.0]), 25.0);
    assert_eq!(distance([1.0, 2.0, 3.0], [4.0, 6.0, 3.0]), 5.0);
    let mut target = vec![0];
    add_and_convert(&mut target, [2, 4, 6], |v| v / 2);
    assert_eq!(
        transform_unmodifiable(&target, |v| v * v).collect::<Vec<_>>(),
        [0, 1, 4, 9]
    );
}

#[test]
fn build_metadata_matches_canvas_brand_and_paper_version_rendering() {
    use build_info::*;
    let time = BuildTime::parse("2026-12-15T01:02:03.123456Z").unwrap();
    let mut manifest = BTreeMap::from([("Git-Branch".into(), "main".into())]);
    let build = ServerBuildInfoImpl::from_manifest(&manifest, time.clone()).unwrap();
    assert_eq!(build.minecraft_version_name, "26.3");
    assert_eq!(build.brand_id, key("canvasmc:canvas"));
    assert!(build.is_brand_compatible(&key("papermc:paper")));
    assert!(build.is_brand_compatible(&key("papermc:folia")));
    assert_eq!(build.as_string(Representation::Simple), "26.3-DEV-");
    assert_eq!(
        build.as_string(Representation::Full),
        "26.3-DEV-main (2026-12-15T01:02:03Z)"
    );
    manifest.insert("Build-Number".into(), "65".into());
    manifest.insert("Git-Commit".into(), "0cb80d2c".into());
    let build = ServerBuildInfoImpl::from_manifest(&manifest, time).unwrap();
    assert_eq!(build.as_string(Representation::Simple), "26.3-65-0cb80d2c");
    assert_eq!(
        build.as_string(Representation::Full),
        "26.3-65-main@0cb80d2c (2026-12-15T01:02:03Z)"
    );
}

#[test]
fn locally_generated_textures_round_trip_with_the_standalone_decoder() {
    use profile::*;
    let decoder = PropertyTextureDecoder(|_: &ProfileProperty| false);
    let mut profile = PaperPlayerProfile::new(Some([0; 16]), Some("Player".into())).unwrap();
    let skin = "http://textures.minecraft.net/texture/abc?a=1&b=2";
    let cape = "https://textures.minecraft.net/texture/def";
    profile
        .set_skin(&decoder, Some(skin), SkinModel::Slim)
        .unwrap();
    profile.set_cape(&decoder, Some(cape)).unwrap();
    assert_eq!(
        profile.textures(&decoder),
        Textures {
            skin: Some(skin.into()),
            model: SkinModel::Slim,
            cape: Some(cape.into()),
            timestamp: 0,
        }
    );
    profile
        .set_skin(&decoder, None, SkinModel::Classic)
        .unwrap();
    assert_eq!(profile.textures(&decoder).cape.as_deref(), Some(cape));
    profile.set_cape(&decoder, None).unwrap();
    assert!(!profile.has_textures());
    let malformed = ProfileProperty {
        name: TEXTURES.into(),
        value: "====".into(),
        signature: None,
    };
    profile.set_property(malformed).unwrap();
    assert_eq!(profile.textures(&decoder), Textures::default());
}

#[test]
fn utility_counting_ops_and_hashing_match_known_boundary_values() {
    use util_support::*;
    assert_eq!(
        sha256(&b"abc"[..]).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256(&[b'a'; 64][..]).unwrap(),
        "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
    );
    assert_eq!(
        sha256(&[b'a'; 56][..]).unwrap(),
        "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"
    );
    let ops = CountingOps { max_depth: 2 };
    let list = ops
        .merge(CountKind::List, CountValue::EMPTY, [CountValue::PRIMITIVE])
        .unwrap();
    let map = ops
        .merge(CountKind::Map, CountValue::EMPTY, [list])
        .unwrap();
    assert_eq!(ops.merge(CountKind::Map, map, []), Ok(map));
    assert_eq!(
        ops.merge(CountKind::List, CountValue::EMPTY, [map]),
        Err(CountError::Depth { maximum: 2 })
    );
    assert_eq!(TriState::decode("NOT_SET"), Some(TriState::NotSet));
    assert_eq!(TriState::decode("not_set"), None);
}

#[test]
fn migration_policy_picks_one_format_and_excludes_current_deleted_dimensions() {
    use world::*;
    let base = MigrationState {
        root_has_world_data: true,
        separate_legacy_root: false,
        has_paper_data: false,
        dimension_exists: true,
        root_data_version: FILE_FIXER_INTRODUCTION_VERSION,
    };
    assert_eq!(base.startup_kind(), Some(MigrationKind::Vanilla));
    assert_eq!(
        MigrationState {
            dimension_exists: false,
            ..base
        }
        .startup_kind(),
        None
    );
    assert_eq!(
        MigrationState {
            separate_legacy_root: true,
            has_paper_data: true,
            ..base
        }
        .startup_kind(),
        Some(MigrationKind::CraftBukkit)
    );
    assert_eq!(
        MigrationState {
            root_has_world_data: false,
            separate_legacy_root: true,
            ..base
        }
        .startup_kind(),
        None
    );
    assert!(dimension_folder(std::path::Path::new("world"), &key("test:a/../b")).is_none());
    assert!(flat_bedrock(
        util::BlockPos::new(0, 126, 0),
        123,
        127,
        true,
        true,
        |_| unreachable!()
    ));
    assert!(!flat_bedrock(
        util::BlockPos::new(0, 127, 0),
        123,
        127,
        true,
        true,
        |_| unreachable!()
    ));
}

#[test]
fn oversized_item_policies_keep_appearance_without_revealing_contents() {
    use sanitizer::*;
    let sanitizer = OversizedSanitizer {
        dont_sanitize: Default::default(),
    };
    assert_eq!(
        sanitizer.projectiles(
            ObfuscationLevel::Oversized,
            &[Projectile::Arrow, Projectile::Firework]
        ),
        Some(Projectile::Firework)
    );
    assert!(
        sanitizer
            .container(ObfuscationLevel::All, &[1, 2])
            .is_empty()
    );
    assert_eq!(
        sanitizer
            .bundle(ObfuscationLevel::All, true, 129)
            .unwrap()
            .collect::<Vec<_>>(),
        [64, 64, 1]
    );
    assert_eq!(
        sanitizer
            .bundle(ObfuscationLevel::All, true, 0)
            .unwrap()
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(sanitizer.bundle(ObfuscationLevel::None, true, 20).is_none());
}

#[test]
fn native_cookie_packet_rejects_unsolicited_responses() {
    use connection::*;
    #[derive(Default)]
    struct Host(Vec<Outbound>, Vec<Event>);
    impl ConnectionHost for Host {
        fn send(&mut self, _: ConnectionHandle, packet: Outbound) {
            self.0.push(packet);
        }
        fn event(&mut self, _: ConnectionHandle, event: Event) {
            self.1.push(event);
        }
    }
    let mut host = Host::default();
    let mut connection = Connection::new(ConnectionHandle(1), None);
    let request = connection
        .retrieve_cookie(&mut host, key("test:request"))
        .unwrap();
    assert_eq!(
        connection.handle_cookie_packet(&mut host, &key("test:foreign"), None),
        Err(Error::UnknownCookie)
    );
    assert_eq!(connection.phase(), Phase::Closed);
    assert!(matches!(
        host.0.last(),
        Some(Outbound::Disconnect {
            reason: DisconnectionReason::InvalidCookie,
            ..
        })
    ));
    assert_eq!(host.1, [Event::CookieCancelled(request)]);
}

#[test]
fn world_import_commits_metadata_before_removing_legacy_data() {
    use std::{fs, io, path::Path};
    use world::*;
    struct Storage {
        saved: bool,
        cleared: bool,
    }
    impl WorldMigrationStorage for Storage {
        type Overrides = bool;
        fn read_fixed_level_data(
            &mut self,
            _: &Path,
        ) -> io::Result<MigrationLevelData<Self::Overrides>> {
            Ok(MigrationLevelData {
                overrides: true,
                persistent_data: Some(BTreeMap::new()),
                explicit_paper_respawn_dimension: None,
                vanilla_respawn_dimension: key("the_nether"),
            })
        }
        fn set_uninitialized(&mut self, initialized: &mut bool) {
            *initialized = false;
        }
        fn generate_uuid(&mut self) -> [u8; 16] {
            [7; 16]
        }
        fn save(&mut self, root: &Path, data: MigratedData<Self::Overrides>) -> io::Result<()> {
            assert_eq!(data.uuid, Some([42; 16]));
            assert_eq!(data.overrides, Some(false));
            assert!(data.persistent_data.is_some());
            assert_eq!(fs::read(root.join("minecraft/game_rules.dat"))?, b"rules");
            self.saved = true;
            Ok(())
        }
        fn clear_legacy_pdc(&mut self, source: &Path) -> io::Result<()> {
            assert!(self.saved);
            assert!(source.join("data/minecraft/game_rules.dat").exists());
            self.cleared = true;
            Ok(())
        }
        fn finish_legacy_import(&mut self, _: &Path) -> io::Result<()> {
            unreachable!()
        }
    }
    let root =
        std::env::temp_dir().join(format!("paper-runtime-test-world-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    struct TestDir(std::path::PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = TestDir(root);
    fs::create_dir_all(root.0.join("data/minecraft")).unwrap();
    fs::write(root.0.join("uid.dat"), [42; 16]).unwrap();
    fs::write(root.0.join("data/minecraft/game_rules.dat"), b"rules").unwrap();
    fs::write(root.0.join("paper-world.yml"), b"version: 1").unwrap();
    let target_dimension = root.0.join("dimensions/minecraft/overworld");
    let context = WorldMigrationContext {
        base_root: root.0.clone(),
        target_dimension: target_dimension.clone(),
        world_name: "world".into(),
        stem: key("overworld"),
        dimension: key("overworld"),
    };
    let mut storage = Storage {
        saved: false,
        cleared: false,
    };
    migrate_vanilla_world(&context, &mut storage).unwrap();
    assert!(storage.saved && storage.cleared);
    assert!(!root.0.join("uid.dat").exists());
    assert!(!root.0.join("data/minecraft/game_rules.dat").exists());
    assert!(target_dimension.join("paper-world.yml").is_file());
}
