use super::{adventure::*, components::*, moonrise::*};
use crate::nbt::{Compound, Tag};
use serde_json::json;
use std::{collections::BTreeMap, rc::Rc};

fn key(name: &str) -> Key {
    Key::parse(name).unwrap()
}

#[test]
fn coordinates_match_canvas_packing_at_signed_boundaries() {
    // CoordinateUtils and vanilla BlockPos.asLong from the pinned Canvas runtime.
    let cases = [
        ([0, 0, 0], 0, 0, 0, [0, 0, 0]),
        (
            [-1, -16, -17],
            -68_719_476_737,
            -16_777_232,
            -65_552,
            [-1, -16, -17],
        ),
        (
            [1, 2, 3],
            12_884_901_889,
            4_398_049_656_834,
            274_877_919_234,
            [1, 2, 3],
        ),
        (
            [-2_097_152, -524_288, 2_097_151],
            9_007_199_252_643_840,
            -9_223_369_837_832_044_544,
            -576_460_743_713_492_992,
            [-2_097_152, -524_288, 2_097_151],
        ),
        (
            [i32::MIN, -1, i32::MAX],
            9_223_372_034_707_292_160,
            4_398_046_511_103,
            274_877_906_943,
            [0, -1, -1],
        ),
    ];
    for ([x, y, z], chunk, section, block, unpacked) in cases {
        assert_eq!(chunk_key(x, z), chunk);
        assert_eq!(chunk_coords(chunk), [x, z]);
        assert_eq!(section_key(x, y, z), section);
        assert_eq!(section_coords(section), unpacked);
        assert_eq!(block_key(x, y, z), block);
        assert_eq!(block_key_from_coords(block_coords(block)), block);
    }
    assert_eq!(
        section_coords(section_key_from_position([-0.1, -16.0, -16.001])),
        [-1, -1, -2]
    );
    assert_eq!(chunk_coordinate(-16.001), -2);
    assert_eq!(chunk_key_from_block(-1, -17), chunk_key(-1, -2));
}

fn block_key_from_coords([x, y, z]: [i32; 3]) -> i64 {
    block_key(x, y, z)
}

#[test]
fn leafpile_word_scans_and_masks_match_java() {
    let mut words = [u64::MAX, 0xfe, 1 << 63];
    assert_eq!(FlatBitsetUtil::first_set(&words, 64, 130), Some(65));
    assert_eq!(FlatBitsetUtil::first_clear(&words, 63, 130), Some(64));
    assert_eq!(FlatBitsetUtil::first_set(&words, 72, 192), Some(191));
    assert_eq!(FlatBitsetUtil::first_set(&words, 72, 191), None);
    assert!(FlatBitsetUtil::clear_range(&mut words, 62, 68));
    assert_eq!(words, [(1 << 62) - 1, 240, 1 << 63]);
    FlatBitsetUtil::and(&mut words, 65, true);
    assert_eq!(words, [(1 << 62) - 1, 0, 1 << 63]);
    assert!(!FlatBitsetUtil::clear_range(&mut words, 0, usize::MAX));
    assert_eq!(
        FlatBitsetUtil::first_set(&words, usize::MAX - 2, usize::MAX),
        None
    );
    let words = FlatBitsetUtil::from_indices(&[0, 63, 65, 65, 193]).unwrap();
    assert_eq!(
        FlatBitsetUtil::indices(&words).collect::<Vec<_>>(),
        [0, 63, 65, 193]
    );
}

#[test]
fn ordered_reference_set_matches_canvas_remove_and_lookahead() {
    let set = IteratorSafeOrderedReferenceSet::default();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(Rc::new);
    for item in [&a, &b, &c] {
        assert!(set.insert(item.clone()));
    }
    assert!(!set.insert(a.clone()));
    let mut fixed = set.iter(false);
    let mut live = set.iter(true);
    assert!(fixed.has_next());
    assert!(set.remove(&a));
    assert!(set.remove(&b));
    assert!(set.insert(d.clone()));
    assert_eq!(fixed.next(), Some(a));
    assert_eq!(fixed.next(), Some(c.clone()));
    assert!(!fixed.has_next());
    assert_eq!(live.next(), Some(c));
    assert_eq!(live.next(), Some(d));
    assert_eq!(live.remove_last(), Some(true));
    assert_eq!(live.remove_last(), None);
    assert_eq!(set.len(), 1);
    drop(fixed);
    drop(live);
    assert_eq!(set.iter(false).map(|item| *item).collect::<Vec<_>>(), ["c"]);
    assert!(set.insert(Rc::new("c")));
    assert_eq!(set.len(), 2);
}

#[test]
fn primitive_and_reference_lists_are_unique_and_swap_remove() {
    let mut list = IntList::default();
    assert!(list.add(i32::MIN));
    assert!(list.add(0));
    assert!(!list.add(0));
    assert!(list.add(1));
    assert!(list.remove(i32::MIN));
    assert_eq!(list.as_slice(), &[1, 0]);
    assert!(list.remove(1));
    assert_eq!(list.as_slice(), &[0]);
    let mut list = ReferenceList::default();
    let a = Rc::new(4);
    let b = Rc::new(4);
    assert!(list.add(a.clone()));
    assert!(list.add(b.clone()));
    assert!(!list.add(a.clone()));
    assert!(list.remove(&a));
    assert!(Rc::ptr_eq(&list.as_slice()[0], &b));
}

#[test]
fn sorted_maps_and_bounded_maps_apply_floor_and_lru() {
    let mut map = Long2IntArraySortedMap::default();
    map.put(100, 4);
    map.put(0, 2);
    assert_eq!(map.get_floor(-1), None);
    assert_eq!(map.get_floor(99), Some(&2));
    assert_eq!(map.put(0, 1), Some(2));
    assert_eq!(map.compute_if_absent(0, |_| unreachable!()), &1);
    let map = SynchronisedLong2ObjectMap::new(2);
    map.put(1, "a");
    map.put(2, "b");
    assert_eq!(map.get(1), Some("a"));
    map.put(3, "c");
    assert_eq!(map.get(2), None);
    assert_eq!(
        map.compute(1, |_, old| {
            assert_eq!(old, Some(&"a"));
            None
        }),
        None
    );
    assert_eq!(map.get(1), None);
    let flags = SynchronisedLong2BooleanMap::new(1);
    assert!(!flags.get_or_compute(1, |_| false));
    assert!(!flags.get_or_compute(1, |_| unreachable!()));
    assert!(flags.get_or_compute(2, |_| true));
    assert!(flags.get_or_compute(1, |_| true));
}

#[test]
fn delayed_flood_matches_canvas_callback_order_and_repropagates() {
    let mut planar = Delayed8WayDistancePropagator2D::default();
    planar.set_source(0, 2).unwrap();
    assert_eq!(planar.level(0), 0);
    let mut events = Vec::new();
    assert!(planar.propagate_updates(|key, old, new| events.push((key, old, new))));
    let keys = [
        0,
        -1,
        4_294_967_295,
        8_589_934_591,
        -4_294_967_296,
        4_294_967_296,
        -4_294_967_295,
        1,
        4_294_967_297,
    ];
    assert_eq!(events.iter().map(|event| event.0).collect::<Vec<_>>(), keys);
    assert_eq!(
        events
            .iter()
            .map(|event| (event.1, event.2))
            .collect::<Vec<_>>(),
        [
            (0, 2),
            (0, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (0, 1)
        ]
    );
    events.clear();
    planar.remove_source(0);
    planar.propagate_updates(|key, old, new| events.push((key, old, new)));
    assert_eq!(events.iter().map(|event| event.0).collect::<Vec<_>>(), keys);
    assert!(events.iter().all(|event| event.2 == 0));
    let mut spatial = Delayed26WayDistancePropagator3D::default();
    let key = section_key(0, 0, 0);
    let neighbor = section_key(1, 1, 1);
    assert!(spatial.set_source(key, 64).is_err());
    spatial.set_source(key, 3).unwrap();
    spatial.set_source(neighbor, 2).unwrap();
    spatial.propagate_updates(|_, _, _| {});
    assert_eq!(spatial.level(section_key(-2, -2, -2)), 1);
    spatial.remove_source(key);
    spatial.propagate_updates(|_, _, _| {});
    assert_eq!(spatial.level(key), 1);
    assert_eq!(spatial.level(neighbor), 2);
    assert_eq!(spatial.level(section_key(-2, -2, -2)), 0);
}

#[test]
fn area_movement_deltas_match_square_difference() {
    use std::collections::BTreeSet;
    let mut area = SingleUserAreaMap::new(());
    let mut positions = BTreeSet::new();
    let expected = |x: i32, z: i32, radius: i32| {
        (x - radius..=x + radius)
            .flat_map(move |x| (z - radius..=z + radius).map(move |z| (x, z)))
            .collect()
    };
    assert!(
        area.add(ChunkArea::new(0, 0, 2).unwrap(), |_, change, x, z| {
            assert_eq!(change, AreaChange::Add);
            assert!(positions.insert((x, z)));
        })
    );
    for (x, z, radius) in [
        (1, 1, 2),
        (0, 2, 2),
        (1, 1, 2),
        (-1, -1, 2),
        (-3, -1, 2),
        (-3, 3, 2),
        (-3, 2, 1),
        (40, -40, 1),
        (40, -40, 0),
    ] {
        assert!(
            area.update(ChunkArea::new(x, z, radius).unwrap(), |_, change, x, z| {
                match change {
                    AreaChange::Add => assert!(positions.insert((x, z))),
                    AreaChange::Remove => assert!(positions.remove(&(x, z))),
                }
            })
        );
        assert_eq!(positions, expected(x, z, radius));
    }
    assert!(ChunkArea::new(i32::MAX, 0, 1).is_err());
    let mut counts = PositionCountingAreaMap::default();
    let a = Rc::new("player");
    let b = Rc::new("player");
    let center = ChunkArea::new(-1, -1, 1).unwrap();
    counts.add(a.clone(), center);
    counts.add(b, center);
    assert_eq!(counts.count(chunk_key(-1, -1)), 2);
    assert_eq!(counts.positions().len(), 9);
    counts.remove(&a);
    assert_eq!(counts.count(chunk_key(-1, -1)), 1);
}

#[test]
fn random_stream_and_allocation_are_bounded() {
    let mut random = ThreadUnsafeRandom::new(42);
    assert_eq!(random.next_int(), -1_170_105_035);
    assert_eq!(random.next_bound(100), Some(63));
    assert_eq!(random.next_bits(33), None);
    let mut random = SimpleThreadUnsafeRandom::new(42);
    assert_eq!(random.next_bound(10), Some(7));
    assert_eq!(random.next_bound(0), None);
    let mut limiter = AllocatingRateLimiter::new(10.0, 1_000_000_000, 0.0, 0);
    limiter.tick(150_000_000);
    assert_eq!(limiter.preview(10), 1);
    assert_eq!(limiter.take(10), 1);
    limiter.tick(200_000_000);
    assert_eq!(limiter.take(10), 1);
    assert_eq!(
        compare_times(i64::MIN + 2, i64::MAX - 2),
        std::cmp::Ordering::Greater
    );
}

#[test]
fn tick_thread_uses_section_ownership_and_player_connection_state() {
    struct Regions;
    impl RegionOwnership for Regions {
        type World = u8;
        type Region = u8;
        fn section_chunk_shift(&self, _: u8) -> u32 {
            2
        }
        fn region_at(&self, world: u8, x: i32, z: i32) -> Option<u8> {
            (world == 1 && (0..4).contains(&x) && (0..4).contains(&z)).then_some(3)
        }
    }
    let context = TickThread::Region {
        world: 1,
        region: 3,
    };
    assert!(context.owns_chunks(&Regions, 1, [0, 0], [3, 3]));
    assert!(!context.owns_chunks(&Regions, 1, [0, 0], [4, 3]));
    assert!(!context.owns_chunk(&Regions, 2, [0, 0]));
    let entity = EntityOwnership {
        world: 1,
        chunk: [0, 0],
        has_null_callback: false,
        removed: true,
        in_region_entities: false,
        in_region_connections: false,
        player: None,
    };
    assert!(context.owns_entity(&Regions, Some(&entity)));
    assert!(!TickThread::Global.owns_entity(&Regions, Some(&entity)));
    assert!(TickThread::Global.owns_entity(
        &Regions,
        Some(&EntityOwnership {
            player: Some(PlayerConnection::Play {
                waiting_for_configuration: true
            }),
            ..entity
        })
    ));
    assert!(TickThread::Shutdown(None).owns_chunk(&Regions, 2, [0, 0]));
}

#[test]
fn registry_matches_canvas_counts_and_adapter_kinds() {
    assert_eq!(TYPES.len(), 122);
    assert_eq!(TYPES.iter().filter(|item| item.persistent).count(), 119);
    assert_eq!(
        TYPES
            .iter()
            .filter(|item| item.kind != ComponentKind::Unimplemented)
            .count(),
        109
    );
    let fingerprint = TYPES
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, component| {
            let kind = match component.kind {
                ComponentKind::Unimplemented => 0,
                ComponentKind::Valued => 1,
                ComponentKind::Flag => 2,
            };
            component
                .key
                .bytes()
                .chain([u8::from(component.persistent), kind])
                .fold(hash, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                })
        });
    assert_eq!(fingerprint, 0xfddf_414d_b5a2_230b);
    let flags = TYPES
        .iter()
        .filter(|item| item.kind == ComponentKind::Flag)
        .map(|item| item.key)
        .collect::<Vec<_>>();
    assert_eq!(
        flags,
        [
            "minecraft:unbreakable",
            "minecraft:intangible_projectile",
            "minecraft:glider",
            "minecraft:waxed"
        ]
    );
    for (index, component) in TYPES.iter().enumerate() {
        assert_eq!(component.id as usize, index);
        assert_eq!(
            PaperDataComponentType::by_key(component.key),
            Some(component)
        );
        assert_eq!(PaperDataComponentType::by_id(component.id), Some(component));
    }
    assert_eq!(
        PaperDataComponentType::by_key("wolf/variant"),
        Some(WOLF_VARIANT.component_type())
    );
    assert!(PaperDataComponentType::by_id(u16::MAX).is_none());
}

#[test]
fn paper_component_view_round_trips_and_patch_removals() {
    let model = ComponentBuilder::<PaperCustomModelData>::default()
        .configure(|model| {
            model.floats.push(2.5);
            model.flags.push(true);
            model.strings.push("hat".into());
        })
        .build(CUSTOM_MODEL_DATA)
        .unwrap();
    let encoded = CUSTOM_MODEL_DATA.encode(model.value()).unwrap();
    // The pinned Paper converter emits the same flags, floats and strings.
    assert_eq!(
        encoded,
        json!({"floats":[2.5],"flags":[true],"strings":["hat"]})
    );
    assert_eq!(CUSTOM_MODEL_DATA.decode(encoded).unwrap(), model);
    assert_eq!(model.value().float(1), None);
    let mut patch = BTreeMap::new();
    CUSTOM_MODEL_DATA.set(&mut patch, model.value()).unwrap();
    MAP_POST_PROCESSING
        .set(&mut patch, &MapPostProcessing::Scale)
        .unwrap();
    DataComponentAdapters::set_flag(&mut patch, UNBREAKABLE, true).unwrap();
    DataComponentAdapters::remove(&mut patch, LORE.component_type());
    assert_eq!(CUSTOM_MODEL_DATA.get(&patch).unwrap(), Some(model));
    assert_eq!(LORE.get(&patch).unwrap(), None);
    let values = DataComponentAdapters::to_adventure(&patch).unwrap();
    assert_eq!(values.get(&key("lore")), Some(&DataComponentValue::Removed));
    assert!(!values.contains_key(&key("map_post_processing")));
    let native = DataComponentAdapters::from_adventure(values).unwrap();
    patch.remove("minecraft:map_post_processing");
    assert_eq!(native, patch);
}

#[test]
fn builders_enforce_bounds_and_copy_owned_values() {
    assert!(LORE.decode(json!(vec!["line"; 257])).is_err());
    assert!(OMINOUS_BOTTLE_AMPLIFIER.decode(json!(5)).is_err());
    assert!(USE_COOLDOWN.decode(json!({"seconds":0})).is_err());
    assert!(ATTACK_RANGE.decode(json!({"hitbox_margin":1.1})).is_err());
    assert!(
        TOOL.decode(json!({"rules":[{"blocks":"stone","speed":0}]}))
            .is_err()
    );
    assert!(ENCHANTMENTS.decode(json!({"sharpness":0})).is_err());
    assert!(PROFILE.decode(json!({"name":"has space"})).is_err());
    assert!(
        TOOLTIP_DISPLAY
            .decode(json!({"hidden_components":["food","minecraft:food","damage"]}))
            .unwrap()
            .value()
            .hidden_components
            .len()
            == 2
    );
    let writable = PaperWritableBookContent {
        pages: vec![Filtered::pass_through("🦀".repeat(512))],
    };
    assert!(WRITABLE_BOOK_CONTENT.encode(&writable).is_ok());
    let over = PaperWritableBookContent {
        pages: vec![Filtered::pass_through("🦀".repeat(513))],
    };
    assert!(WRITABLE_BOOK_CONTENT.encode(&over).is_err());
    let mut sign = PaperSignText::default();
    sign.set_lines(vec![Component::literal("hi")]).unwrap();
    assert_eq!(sign.lines(false)[0].0.get_string(), "hi");
    assert_eq!(sign.lines(false)[3].0.get_string(), "");
    assert!(sign.set_line(4, Component::empty()).is_err());
    let view = SIGN_TEXT_FRONT
        .decode(SIGN_TEXT_FRONT.encode(&sign).unwrap())
        .unwrap();
    assert_eq!(view.value(), &sign);
    let copy = view
        .to_builder()
        .configure(|sign| sign.has_glowing_text = true)
        .build(SIGN_TEXT_FRONT)
        .unwrap();
    assert!(!view.value().has_glowing_text && copy.value().has_glowing_text);
}

#[test]
fn collection_adapters_preserve_slots_and_profile_variants() {
    let input =
        json!([{"slot":255,"item":"minecraft:stone"},{"slot":1,"item":{"id":"dirt","count":2}}]);
    let container = CONTAINER.decode(input).unwrap();
    assert_eq!(container.value().0.len(), 256);
    assert!(container.value().0[0].is_none());
    let round_trip = CONTAINER
        .decode(CONTAINER.encode(container.value()).unwrap())
        .unwrap();
    assert_eq!(round_trip, container);
    assert!(
        CONTAINER
            .decode(json!([{"slot":256,"item":"stone"}]))
            .is_err()
    );
    assert!(SULFUR_CUBE_CONTENT.decode(json!("minecraft:air")).is_err());
    let profile = PROFILE.decode(json!("Player")).unwrap();
    assert!(profile.value().dynamic());
    let mut profile = profile.into_value();
    let property = ProfileProperty {
        name: "textures".into(),
        value: "skin".into(),
        signature: None,
    };
    profile.add_property(property.clone()).unwrap();
    profile.add_property(property).unwrap();
    assert_eq!(profile.properties.len(), 1);
    assert!(!profile.dynamic());
}

#[test]
fn adventure_gson_nbt_and_legacy_match_canvas_observations() {
    let mut component = Component::literal("A").with_color(TextColor::named("red").unwrap());
    component.style.bold = Some(true);
    component.append(Component::literal("B").with_color(TextColor::from_rgb(0x12a853)));
    let gson = GsonComponentSerializer::serialize(&component).unwrap();
    assert_eq!(
        gson,
        r##"{"bold":true,"color":"red","extra":[{"color":"#12A853","text":"B"}],"text":"A"}"##
    );
    assert_eq!(
        GsonComponentSerializer::deserialize(&gson).unwrap(),
        component
    );
    let snbt = DisplayNbtComponentSerializer::serialize(&component).unwrap();
    assert_eq!(
        snbt,
        r##"{bold:1b,color:"red",extra:[{color:"#12A853",text:"B"}],text:"A"}"##
    );
    assert_eq!(
        DisplayNbtComponentSerializer::deserialize(&snbt).unwrap(),
        component
    );
    assert_eq!(
        LegacyComponentSerializer::SECTION
            .serialize(&component)
            .unwrap(),
        "§c§lA§x§1§2§a§8§5§3§lB"
    );
    let legacy = LegacyComponentSerializer::SECTION.deserialize("§cA§lB§rC");
    assert_eq!(
        GsonComponentSerializer::serialize(&legacy).unwrap(),
        r#"{"extra":[{"color":"red","extra":[{"bold":true,"text":"B"}],"text":"A"},"C"],"text":""}"#
    );
    assert_eq!(
        LegacyComponentSerializer::AMPERSAND
            .deserialize("&#12a853X")
            .style
            .color,
        Some(TextColor::from_rgb(0x12a853))
    );
}

#[test]
fn style_distinguishes_gson_and_adventure_click_payloads() {
    let mut file = Component::literal("file");
    file.style.click_event = Some(ClickEvent::OpenFile("x".into()));
    let snbt = DisplayNbtComponentSerializer::serialize(&file).unwrap();
    assert_eq!(
        snbt,
        r#"{click_event:{action:"open_file",path:"x"},text:"file"}"#
    );
    assert_eq!(
        DisplayNbtComponentSerializer::deserialize(&snbt).unwrap(),
        file
    );
    let gson = GsonComponentSerializer::serialize(&file).unwrap();
    assert_eq!(
        gson,
        r#"{"click_event":{"action":"open_file"},"text":"file"}"#
    );
    assert!(
        GsonComponentSerializer::deserialize(&gson)
            .unwrap()
            .style
            .click_event
            .is_none()
    );

    let mut hover = Component::literal("hover");
    hover.style.hover_event = Some(Box::new(HoverEvent::ShowText(Component::literal("note"))));
    hover.style.click_event = Some(ClickEvent::OpenUrl("example.org".into()));
    let gson = GsonComponentSerializer::serialize(&hover).unwrap();
    assert_eq!(
        gson,
        r#"{"click_event":{"action":"open_url","url":"https://example.org"},"hover_event":{"action":"show_text","value":"note"},"text":"hover"}"#
    );
    let old = r#"{"text":"hover","clickEvent":{"action":"open_url","value":"https://example.org"},"hoverEvent":{"action":"show_text","contents":"note"}}"#;
    assert_eq!(
        GsonComponentSerializer::deserialize(old).unwrap(),
        GsonComponentSerializer::deserialize(&gson).unwrap()
    );

    let custom = Style {
        click_event: Some(ClickEvent::Custom {
            id: "paper:demo".into(),
            payload: Some(Tag::IntArray(vec![1, 2])),
        }),
        italic: Some(false),
        ..Style::EMPTY
    };
    let native = AdventureCodecs::style_to_json(&custom).unwrap();
    let value = AdventureCodecs::style_from_json(native).unwrap();
    assert_eq!(value.italic, Some(false));
    let text = Component::literal("click").with_style(custom);
    let gson = GsonComponentSerializer::serialize(&text).unwrap();
    assert!(gson.contains(r#""payload":"[I;1,2]""#));
    assert_eq!(GsonComponentSerializer::deserialize(&gson).unwrap(), text);
}

#[test]
fn legacy_hover_preserves_snbt_and_wrapper_preserves_identity() {
    let item = NbtLegacyHoverEventSerializer::deserialize_item(
        r#"{id:"minecraft:stone",Count:3b,tag:{test:[I;1,2]}}"#,
    )
    .unwrap();
    let HoverEvent::ShowItem(item) = item else {
        panic!("expected item")
    };
    assert_eq!(item.count, 3);
    assert_eq!(
        NbtLegacyHoverEventSerializer::serialize_item(&item).unwrap(),
        r#"{Count:3b,id:"minecraft:stone",tag:{test:[I;1,2]}}"#
    );
    assert!(NbtCodec::decode("1,value:2").is_err());
    assert_eq!(
        NbtCodec::decode("2.5f").unwrap(),
        Tag::Float(2.5f32.to_bits())
    );
    let original = Component::literal("wrapper");
    let wrapped = AdventureComponent::new(original.clone());
    assert!(wrapped.deep_converted_if_present().is_none());
    assert_eq!(wrapped.deep_converted().unwrap(), &original);
    assert!(wrapped.deep_converted_if_present().is_some());
    assert_eq!(
        PaperAdventure::as_adventure(Some(&VanillaComponent::Wrapped(wrapped))),
        original
    );
}

#[test]
fn callback_budget_and_chat_format_are_observable() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    let calls = ArcCounter::default();
    let provider = ClickCallbackProvider::adventure();
    let at = Instant::now();
    let event = provider.register_at(
        [1, 2, 3, 4],
        CallbackOptions {
            lifetime: Some(Duration::from_secs(1)),
            uses: Some(2),
        },
        at,
        {
            let calls = calls.clone();
            move |audience: &u32, response: &Compound| {
                assert_eq!(response.get("id"), Some(&Tag::IntArray(vec![1, 2, 3, 4])));
                calls.0.fetch_add(*audience, Ordering::Relaxed);
            }
        },
    );
    let ClickEvent::Custom { id, payload } = event else {
        panic!("expected callback click")
    };
    assert!(!provider.invoke(&7, DIALOG_CLICK_CALLBACK_KEY, payload.as_ref(), at));
    assert!(provider.invoke(&7, &id, payload.as_ref(), at));
    assert!(provider.invoke(&3, &id, payload.as_ref(), at));
    assert!(!provider.invoke(&1, &id, payload.as_ref(), at));
    assert_eq!(calls.0.load(Ordering::Relaxed), 10);
    assert_eq!(
        format_chat("%2$s to %1$-5s (%<S) %%", ["me", "hi"]).unwrap(),
        "hi to me    (ME) %"
    );
    assert_eq!(
        ChatProcessor::render_legacy("[%s] %s", "Ada", &Component::literal("hello"))
            .unwrap()
            .get_string(),
        "[Ada] hello"
    );
    assert!(format_chat("%3$s", ["me", "hi"]).is_err());

    #[derive(Clone, Default)]
    struct ArcCounter(std::sync::Arc<AtomicU32>);
}

#[test]
fn snbt_formats_signed_scalars_and_applies_vanilla_operations() {
    let input = r#"{ "0": 1, "true": 2, xx: "a\x01", small: 0.0001d, large: 10000000.0f }"#;
    let parsed = NbtCodec::decode(input).unwrap();
    assert_eq!(
        NbtCodec::encode(&parsed).unwrap(),
        r#"{"0":1,large:1.0E7f,small:1.0E-4d,"true":2,xx:"a\x01"}"#
    );
    assert_eq!(NbtCodec::decode("bool(bool(-2L))").unwrap(), Tag::Byte(1));
    assert_eq!(
        NbtCodec::decode(r#"uuid("00000001-0000-0002-0000-0003ffffffff")"#).unwrap(),
        Tag::IntArray(vec![1, 2, 3, -1])
    );
    assert!(NbtCodec::decode("bool(1,2)").is_err());
    assert!(NbtCodec::decode("bool(1), extra:2").is_err());
}

#[test]
fn item_bridge_preserves_builder_defaults_and_rejects_invalid_inputs() {
    let shield = ItemComponentTypesBridge::blocks_attacks()
        .build(BLOCKS_ATTACKS)
        .unwrap();
    assert!(shield.value().damage_reductions.is_empty());
    assert_eq!(shield.value().disable_cooldown_scale, 1.0);
    let sword = ItemComponentTypesBridge::weapon().build(WEAPON).unwrap();
    assert_eq!(sword.value().item_damage_per_attack, 1);
    let hat = ItemComponentTypesBridge::equippable(EquipmentSlot::Head)
        .build(EQUIPPABLE)
        .unwrap();
    assert!(hat.value().dispensable);
    assert_eq!(hat.value().slot, EquipmentSlot::Head);
    assert!(ItemComponentTypesBridge::villager_food(0).is_err());
    assert!(ItemComponentTypesBridge::use_cooldown(f32::NAN).is_err());
    assert_eq!(
        AttributeModifierDisplayBridge::override_text(&Component::literal("tool")).unwrap(),
        PaperAttributeModifierDisplay::Override {
            value: json!("tool")
        }
    );
}

#[test]
fn adventure_native_component_provider_round_trips_nbt_and_removals() {
    use crate::components::{DataComponentPatch, NbtValues, PatchEntry};

    let mut patch = DataComponentPatch::default();
    patch.set("minecraft:damage", Tag::Int(20));
    patch.remove("minecraft:food");
    patch.set("minecraft:map_post_processing", Tag::Int(0));
    let mut adventure = DataComponentValueConverter::from_native(&patch, &NbtValues).unwrap();
    assert_eq!(adventure.len(), 2);
    let damage = adventure.get(&key("damage")).unwrap();
    assert_eq!(
        DataComponentValueConverter::to_json(damage).unwrap(),
        Some(json!(20))
    );
    assert_eq!(
        adventure.get(&key("food")),
        Some(&AdventureDataValue::Removed)
    );
    adventure.insert(key("max_stack_size"), AdventureDataValue::Json(json!(16)));
    let converted = DataComponentValueConverter::to_native(&adventure, &NbtValues).unwrap();
    assert_eq!(
        converted.entry("minecraft:damage").unwrap().value(),
        Some(&Tag::Int(20))
    );
    assert!(matches!(
        converted.entry("minecraft:food"),
        Some(PatchEntry::Remove(_))
    ));
    assert_eq!(
        converted.entry("minecraft:max_stack_size").unwrap().value(),
        Some(&Tag::Int(16))
    );
    adventure.insert(key("max_stack_size"), AdventureDataValue::Json(json!(0)));
    assert!(DataComponentValueConverter::to_native(&adventure, &NbtValues).is_err());
}
