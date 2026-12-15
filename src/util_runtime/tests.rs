use super::{
    debug::*,
    debugchart::*,
    eventlog::*,
    monitoring::*,
    packrat::{commands::*, *},
};
use crate::{
    command_args::{Argument, Reader},
    command_exec::sync::SuggestionContext,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::BTreeSet,
    io::{Read, Write},
    rc::Rc,
    sync::{Arc, Mutex},
};

#[test]
fn recursive_grammar_and_positive_memoization() {
    let depth = Atom::new("depth");
    let base = Atom::new("base");
    let nested = Atom::new("nested");
    let mut dictionary = Dictionary::default();
    let inner = dictionary.named_with_alias(&depth, &nested);
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    dictionary.put_complex(&base, StringReaderTerms::word("leaf"), move |_| {
        count.set(count.get() + 1);
        Some(0)
    });
    let base_term = dictionary.named_with_alias(&base, &nested);
    let depth_term = Term::alternative([
        Term::sequence([
            StringReaderTerms::character('('),
            Term::cut(),
            inner,
            StringReaderTerms::character(')'),
        ]),
        Term::sequence([Term::positive_lookahead(base_term.clone()), base_term]),
    ]);
    let top = dictionary.put_term(&depth, depth_term, move |scope| {
        scope.get(&nested).unwrap() + 1
    });
    let grammar = Grammar::new(dictionary, top).unwrap();
    let mut reader = Reader::new(" ( ( leaf )) tail");
    assert_eq!(grammar.parse_for_commands(&mut reader).unwrap(), 3);
    assert_eq!(reader.remaining(), " tail");
    assert_eq!(calls.get(), 1);
}

#[test]
fn cut_scope_and_longest_diagnostics() {
    let top = Atom::<i32>::new("top");
    let marker = Atom::new("value");
    let mut dictionary = Dictionary::default();
    let seen = marker.clone();
    let alternatives = Term::alternative([
        Term::sequence([
            StringReaderTerms::character('a'),
            Term::marker(marker.clone(), 1),
            StringReaderTerms::character('x'),
        ]),
        Term::sequence([
            StringReaderTerms::character('a'),
            Term::cut(),
            StringReaderTerms::characters('y', 'z'),
        ]),
        Term::sequence([
            StringReaderTerms::character('a'),
            Term::marker(marker.clone(), 3),
        ]),
    ]);
    let rule = dictionary.put_term(
        &top,
        Term::sequence([Term::marker(marker, 7), alternatives]),
        move |scope| *scope.get(&seen).unwrap(),
    );
    let grammar = Grammar::new(dictionary, rule).unwrap();
    assert_eq!(
        grammar.parse_for_commands(&mut Reader::new("ay")).unwrap(),
        7
    );
    let mut reader = Reader::new("😀 a q");
    reader.reset("😀".len());
    let error = grammar.parse_for_commands(&mut reader).unwrap_err();
    assert_eq!(error.cursor, Some(5));
    assert_eq!(error.arguments, vec!["x"]);
    assert_eq!(reader.offset(), "😀".len());

    let input = "😀 a ";
    let suggestions = grammar.parse_for_suggestions(SuggestionContext {
        input,
        start: "😀".len(),
    });
    assert_eq!(
        suggestions
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>(),
        ["x", "y", "z"]
    );
    assert!(suggestions.iter().all(|s| s.range == (5..5)));
}

#[test]
fn negative_memoization_and_silent_lookahead() {
    let mut dictionary = Dictionary::default();
    let failure = dictionary.put(
        &Atom::<()>::new("failure"),
        |state: &mut ParseState<'_, '_>| {
            let start = state.mark();
            state.input_mut().read();
            state.store(
                start,
                SuggestionSupplier::Empty,
                DelayedException::new("test.failure", vec![]),
            );
            None
        },
    );
    let mut state = ParseState::new(Reader::new("abc"), &dictionary);
    assert!(state.quietly(|state| state.parse(&failure)).is_none());
    assert_eq!(state.mark(), 1);
    assert_eq!(state.errors().entries().len(), 1);
    state.restore(0);
    assert!(state.parse(&failure).is_none());
    assert_eq!(state.mark(), 0);
    assert_eq!(state.errors().entries().len(), 1);

    let terminal = Term::negative_lookahead(StringReaderTerms::character('d'));
    assert!(terminal.parse(&mut state, &mut Control::Unbound));
    assert_eq!(state.mark(), 0);
    assert_eq!(state.errors().entries().len(), 1);
}

#[test]
fn command_rules_and_resource_completion() {
    let mut dictionary = Dictionary::default();
    let identifier = dictionary.put(&Atom::new("id"), IdentifierParseRule);
    let resource = dictionary.put(
        &Atom::new("lookup"),
        ResourceLookupRule {
            id_parser: identifier.clone(),
            context: (),
            validate_element: |_: &(), reader: &Reader<'_>, id: &str| {
                if id == "minecraft:dark_oak" {
                    Ok(id.to_owned())
                } else {
                    Err(reader.error("argument.resource.not_found", vec![id.into()]))
                }
            },
            resources: ResourceSuggestion(Rc::new(|| {
                vec!["minecraft:dark_oak".into(), "custom:other".into()]
            })),
        },
    );
    let number = dictionary.put(
        &Atom::new("run"),
        NumberRunParseRule {
            accepts: |ch: char| ch.is_ascii_digit() || ch == '_',
            no_value: DelayedException::new("test.number", vec![]),
            invalid_underscore: DelayedException::new("test.underscore", vec![]),
        },
    );
    let word = dictionary.put(
        &Atom::new("word"),
        UnquotedStringParseRule {
            min_size: 2,
            error: DelayedException::new("test.word", vec![]),
        },
    );
    let pattern = dictionary.put(
        &Atom::new("pattern"),
        GreedyPatternParseRule {
            match_prefix: |text: &str| text.starts_with("abc").then_some(3),
            error: DelayedException::new("test.pattern", vec![]),
        },
    );
    let predicate = dictionary.put(
        &Atom::new("predicate"),
        GreedyPredicateParseRule {
            min_size: 1,
            max_size: 2,
            accepts: |ch: char| ch.is_ascii_digit(),
            error: DelayedException::new("test.predicate", vec![]),
        },
    );
    let tag = dictionary.put(&Atom::new("snbt"), TagParseRule);
    let grammar = Grammar::new(dictionary, resource).unwrap();
    for (input, rule, expected, rest) in [
        (" :oak", &identifier, "minecraft:oak", ""),
        (" 1__2,", &number, "1__2", ","),
        (" hello!", &word, "hello", "!"),
        ("abcd", &pattern, "abc", "d"),
        ("123", &predicate, "12", "3"),
    ] {
        let mut state = grammar.state(Reader::new(input));
        assert_eq!(*state.parse(rule).unwrap(), expected);
        assert_eq!(state.input().remaining(), rest);
    }
    let mut state = grammar.state(Reader::new(" 12_"));
    assert!(state.parse(&number).is_none());
    assert_eq!(state.mark(), 1);
    assert_eq!(state.errors().cursor(), Some(1));
    let mut state = grammar.state(Reader::new(" {name:\"bee\"} tail"));
    assert!(state.parse(&tag).is_some());
    assert_eq!(state.input().remaining(), " tail");
    let suggestions = grammar.parse_for_suggestions(SuggestionContext {
        input: "  oak",
        start: 0,
    });
    assert_eq!(suggestions[0].text, "minecraft:dark_oak");
    assert_eq!(suggestions[0].range, 2..5);

    let mapped = ParserBasedArgument::new(grammar.map_result(|id| id.len()));
    assert_eq!(mapped.parse(&mut Reader::new("dark_oak")).unwrap(), 18);
    assert_eq!(
        mapped
            .list_suggestions(SuggestionContext {
                input: "oak",
                start: 0
            })
            .len(),
        1
    );
}

#[test]
fn separated_repetition_and_finish_cursor() {
    let mut dictionary = Dictionary::default();
    let item = dictionary.put_term(
        &Atom::new("item"),
        StringReaderTerms::character('a'),
        |_| 'a',
    );
    let values = Atom::new("values");
    let output = values.clone();
    let top = dictionary.put_term(
        &Atom::new("list"),
        Term::repeated_with_separator(
            item.clone(),
            values.clone(),
            StringReaderTerms::character(','),
            1,
            true,
        ),
        move |scope| scope.get(&output).unwrap().clone(),
    );
    let strict = dictionary.put_term(
        &Atom::new("strict"),
        Term::repeated_with_separator(
            item,
            values.clone(),
            StringReaderTerms::character(','),
            1,
            false,
        ),
        move |scope| scope.get(&values).unwrap().clone(),
    );
    let grammar = Grammar::new(dictionary, top).unwrap();
    let mut state = grammar.state(Reader::new("a,a,"));
    assert_eq!(*grammar.parse(&mut state).unwrap(), ['a', 'a']);
    assert_eq!(state.mark(), 4);
    assert_eq!(state.errors().entries().len(), 1);
    let mut state = grammar.state(Reader::new("a,"));
    assert!(state.parse_top_rule(&strict).is_none());
    assert_eq!(state.mark(), 0);
    let mut collector = ErrorCollector::default();
    collector.store(ErrorEntry {
        offset: 1,
        cursor: 1,
        suggestions: SuggestionSupplier::Empty,
        reason: ErrorReason::Message("short".into()),
    });
    collector.finish(3);
    assert_eq!(collector.cursor(), Some(3));
    assert!(collector.entries().is_empty());
}

#[test]
fn all_debug_registry_entries_and_wire_dispatch() {
    let expected = [
        ("dedicated_server_tick_time", 0),
        ("bees", 0),
        ("brains", 0),
        ("breezes", 0),
        ("goal_selectors", 0),
        ("entity_paths", 0),
        ("entity_block_intersections", 100),
        ("bee_hives", 0),
        ("pois", 0),
        ("redstone_wire_orientations", 200),
        ("village_sections", 0),
        ("raids", 0),
        ("structures", 0),
        ("game_event_listeners", 0),
        ("neighbor_updates", 200),
        ("game_events", 60),
    ];
    for (id, (name, expiry)) in expected.into_iter().enumerate() {
        let subscription = DebugSubscriptions::by_id(id as u32).unwrap();
        assert_eq!(subscription.expire_after_ticks(), expiry);
        assert_eq!(
            DebugSubscriptions::by_name(&format!("minecraft:{name}")),
            Some(subscription)
        );
        assert_eq!(subscription.has_value_codec(), id != 0);
        if id != 0 {
            let empty = subscription.empty_update();
            let mut bytes = Vec::new();
            empty.encode(&mut bytes).unwrap();
            assert_eq!(bytes, [id as u8, 0]);
            assert_eq!(DebugUpdate::decode(&mut &bytes[..]).unwrap(), empty);
        }
    }
    let value = DebugValue::Bees(DebugBeeInfo {
        hive_pos: None,
        flower_pos: None,
        travel_ticks: -1,
        blacklisted_hives: vec![],
    });
    let update = DebugSubscription::Bees.pack_update(Some(value.clone()));
    let mut bytes = Vec::new();
    update.encode(&mut bytes).unwrap();
    assert_eq!(bytes, [1, 1, 0, 0, 255, 255, 255, 255, 15, 0]);
    assert_eq!(DebugUpdate::decode(&mut &bytes[..]).unwrap(), update);
    let event = DebugSubscription::Bees.pack_event(value);
    let mut bytes = Vec::new();
    event.encode(&mut bytes).unwrap();
    assert_eq!(DebugEvent::decode(&mut &bytes[..]).unwrap(), event);
}

const CHUNK: ChunkPos = ChunkPos::new(-1, 0);
const BLOCK: [i32; 3] = [-1, 64, 0];
const ENTITY: EntityDebugKey = EntityDebugKey {
    uuid: [3; 16],
    network_id: 43,
};

#[derive(Default)]
struct RegionFixture {
    viewers: Vec<DebugViewer>,
    bee: Arc<Mutex<Option<DebugValue>>>,
    poi: Option<DebugPoiInfo>,
}

impl DebugRegion for RegionFixture {
    fn local_players(&self) -> &[DebugViewer] {
        &self.viewers
    }

    fn register_existing(&self, synchronizers: &mut LevelDebugSynchronizers) {
        for target in [DebugTarget::Block(BLOCK), DebugTarget::Entity(ENTITY)] {
            let value = self.bee.clone();
            synchronizers.register(
                target,
                DebugSubscription::Bees,
                Arc::new(move || value.lock().unwrap().clone()),
            );
        }
    }

    fn pois_in_chunk(&self, chunk: ChunkPos) -> Vec<DebugPoiInfo> {
        self.poi
            .iter()
            .filter(|_| chunk == CHUNK)
            .cloned()
            .collect()
    }

    fn poi(&self, pos: [i32; 3]) -> Option<DebugPoiInfo> {
        self.poi.as_ref().filter(|poi| poi.pos == pos).cloned()
    }

    fn is_village(&self, pos: [i32; 3]) -> bool {
        self.poi.is_some() && pos == [-8, 72, 8]
    }
}

fn viewer(id: u8, subscriptions: impl IntoIterator<Item = DebugSubscription>) -> DebugViewer {
    DebugViewer {
        id: [id; 16],
        subscriptions: subscriptions.into_iter().collect(),
        chunks: BTreeSet::from([CHUNK]),
        entities: BTreeSet::from([ENTITY]),
    }
}

fn bee(travel_ticks: i32) -> DebugValue {
    DebugValue::Bees(DebugBeeInfo {
        hive_pos: Some(BLOCK),
        flower_pos: None,
        travel_ticks,
        blacklisted_hives: vec![],
    })
}

#[test]
fn synchronizers_send_initial_values_deltas_and_clears_only_to_tracking_subscribers() {
    let mut region = RegionFixture {
        viewers: vec![viewer(1, [DebugSubscription::Bees]), viewer(2, [])],
        ..RegionFixture::default()
    };
    let subscribers = ServerDebugSubscribers::default();
    let mut level = LevelDebugSynchronizers::default();
    assert!(level.is_sleeping());
    let mut output = Vec::new();
    let tick =
        |level: &mut LevelDebugSynchronizers, region: &RegionFixture, output: &mut Vec<_>| {
            subscribers.tick(
                region
                    .viewers
                    .iter()
                    .map(|player| (player.id, &player.subscriptions)),
            );
            level.tick(&subscribers, region, &mut |player, packet| {
                output.push((player, packet))
            });
        };

    *region.bee.lock().unwrap() = Some(bee(1));
    tick(&mut level, &region, &mut output);
    assert!(!level.is_sleeping());
    assert_eq!(output.len(), 2);
    assert!(output.iter().all(|(player, _)| *player == [1; 16]));
    output.clear();
    tick(&mut level, &region, &mut output);
    assert!(output.is_empty());

    region.viewers[1]
        .subscriptions
        .insert(DebugSubscription::Bees);
    tick(&mut level, &region, &mut output);
    assert_eq!(output.len(), 2);
    assert!(output.iter().all(|(player, _)| *player == [2; 16]));
    output.clear();
    *region.bee.lock().unwrap() = None;
    tick(&mut level, &region, &mut output);
    assert_eq!(output.len(), 4);
    assert!(output.iter().all(|(_, packet)| match packet {
        DebugPacket::Block(_, update) | DebugPacket::Entity(_, update) => update.value.is_none(),
        _ => false,
    }));
    output.clear();
    level.drop_block_entity(BLOCK, &region, &mut |player, packet| {
        output.push((player, packet))
    });
    assert_eq!(output.len(), 2);
    output.clear();
    level.drop_entity(ENTITY);
    *region.bee.lock().unwrap() = Some(bee(2));
    tick(&mut level, &region, &mut output);
    assert!(output.is_empty());
    region.viewers.clear();
    tick(&mut level, &region, &mut output);
    assert!(level.is_sleeping());
    region.viewers.push(viewer(1, [DebugSubscription::Bees]));
    tick(&mut level, &region, &mut output);
    assert_eq!(output.len(), 2);
}

#[test]
fn pois_and_village_sections_use_initial_and_tracked_updates() {
    let mut region = RegionFixture {
        viewers: vec![viewer(
            1,
            [DebugSubscription::Pois, DebugSubscription::VillageSections],
        )],
        poi: Some(DebugPoiInfo {
            pos: BLOCK,
            poi_type: 2,
            free_ticket_count: 1,
        }),
        ..RegionFixture::default()
    };
    let subscribers = ServerDebugSubscribers::default();
    subscribers.tick(
        region
            .viewers
            .iter()
            .map(|player| (player.id, &player.subscriptions)),
    );
    let mut level = LevelDebugSynchronizers::default();
    let mut packets = Vec::new();
    level.tick(&subscribers, &region, &mut |_, packet| packets.push(packet));
    assert_eq!(packets.len(), 28);
    assert_eq!(
        packets
            .iter()
            .filter(|packet| matches!(
                packet,
                DebugPacket::Block(
                    _,
                    DebugUpdate {
                        value: Some(DebugValue::VillageSections),
                        ..
                    }
                )
            ))
            .count(),
        1
    );
    packets.clear();
    region.poi = None;
    level.drop_poi(BLOCK, &region, &mut |_, packet| packets.push(packet));
    assert_eq!(packets.len(), 4);
    assert!(packets.into_iter().all(|packet| matches!(
        packet,
        DebugPacket::Block(_, DebugUpdate { value: None, .. })
    )));
}

#[test]
fn local_ring_and_remote_sample_defaults() {
    let mut local = LocalSampleLogger::with_defaults(2, vec![99, 7]);
    local.log_sample(-1);
    assert_eq!(local.get_dimension(0, 1), 0);
    for i in 0..241 {
        local.log_partial_sample(i * 2, 1);
        local.log_sample(i);
    }
    assert_eq!(local.capacity(), 240);
    assert_eq!(local.size(), 240);
    assert_eq!(local.get(0), 1);
    assert_eq!(local.get_dimension(239, 1), 480);
    local.reset();
    local.log_sample(4);
    assert_eq!(local.get_dimension(0, 1), 7);

    let subscribers = ServerDebugSubscribers::default();
    let tick = BTreeSet::from([DebugSubscription::DedicatedServerTickTime]);
    let mut packets = Vec::new();
    let mut send = |player, packet: &DebugSamplePacket| packets.push((player, packet.clone()));
    let mut remote = RemoteSampleLogger::with_defaults(
        2,
        vec![0, 17],
        &subscribers,
        RemoteDebugSampleType::TickTime,
        &mut send,
    );
    remote.log_full_sample(&[1, 2]);
    subscribers.tick([([1; 16], &tick)]);
    remote.log_sample(3);
    remote.log_partial_sample(5, 1);
    remote.log_full_sample(&[4]);
    assert_eq!(packets.len(), 2);
    assert_eq!(packets[0].1.sample, [3, 17]);
    assert_eq!(packets[1].1.sample, [4, 5]);
    let mut bytes = Vec::new();
    packets[1].1.encode(&mut bytes).unwrap();
    assert_eq!(
        DebugSamplePacket::decode(&mut &bytes[..]).unwrap(),
        packets[1].1
    );
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct LogEvent {
    value: String,
}

#[test]
fn event_log_gzip_rotation_retention_and_independent_readers() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let directory = EventLogDirectory::open(temp.path(), ".log")?;
    let leap_day = LogDate::new(2024, 2, 29).unwrap();
    let march = LogDate::new(2024, 3, 1).unwrap();
    assert!(LogDate::new(2100, 2, 29).is_none());
    assert_eq!(FileId::parse("20240229+235959-1").unwrap().date, leap_day);
    assert!(FileId::parse("20240229+2459-1").is_none());
    let raw = directory.create_new_file(leap_day)?;
    assert_eq!(raw.path.file_name().unwrap(), "20240229-1.log");
    let log = JsonEventLog::<LogEvent>::open(&raw.path)?;
    let first = LogEvent {
        value: "<a>\n\u{1f41d}".into(),
    };
    let second = LogEvent { value: "b".into() };
    log.write(&first)?;
    let mut a = log.open_reader();
    assert_eq!(a.read_next()?, Some(first));
    assert_eq!(a.read_next()?, None);
    log.write(&second)?;
    let mut b = log.open_reader();
    log.close();
    assert_eq!(a.read_next()?.as_ref(), Some(&second));
    assert_ne!(b.read_next()?.as_ref(), Some(&second));
    assert_eq!(b.read_next()?.as_ref(), Some(&second));
    assert_eq!(b.read_next()?, None);

    let mut files = directory.list_files()?;
    files.compress_all();
    assert!(files.take_failures().is_empty());
    assert!(!raw.path.exists());
    let compressed = files.iter().next().unwrap();
    assert_eq!(compressed.path().file_name().unwrap(), "20240229-1.log.gz");
    let mut reader = JsonEventLogReader::<LogEvent, _>::create(compressed.open_reader()?.unwrap());
    assert_eq!(reader.read_next()?.unwrap().value, "<a>\n\u{1f41d}");
    assert_eq!(reader.read_next()?.as_ref(), Some(&second));
    assert_eq!(reader.read_next()?, None);

    let next = directory.create_new_file(leap_day)?;
    assert_eq!(next.id.index, 2);
    let current = directory.create_new_file(march)?;
    assert_eq!(current.id.index, 1);
    std::fs::File::create(temp.path().join("20240230-1.log"))?.write_all(b"ignored")?;
    let mut files = directory.list_files()?;
    assert_eq!(files.ids().len(), 3);
    files.prune(march, 1);
    assert!(files.take_failures().is_empty());
    assert_eq!(files.ids(), BTreeSet::from([current.id]));
    assert_eq!(directory.list_files()?.ids(), files.ids());
    Ok(())
}

#[test]
fn log_compression_keeps_original_on_collision() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = EventLogDirectory::open(temp.path(), ".log")?;
    let raw = dir.create_new_file(LogDate::new(2026, 12, 14).unwrap())?;
    raw.open_channel()?.write_all(b"original")?;
    let destination = raw.path.with_extension("log.gz");
    std::fs::write(destination, b"other log")?;
    assert_eq!(
        raw.compress().unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    let mut content = String::new();
    raw.open_reader()?.unwrap().read_to_string(&mut content)?;
    assert_eq!(content, "original");
    Ok(())
}

#[test]
fn monitoring_reports_raw_history_and_smoothed_milliseconds() {
    struct Metrics([i64; 100], f32);
    impl ServerTickMetrics for Metrics {
        fn tick_times_nanos(&self) -> &[i64] {
            &self.0
        }
        fn current_smoothed_tick_time(&self) -> f32 {
            self.1
        }
    }

    let metrics = Metrics([6_250_000; 100], 6.25);
    MinecraftServerStatistics::register_jmx_monitoring(&metrics, |name, stats| {
        assert_eq!(name, "net.minecraft.server:type=Server");
        assert_eq!(
            stats.get_attribute("tickTimes"),
            Some(StatisticValue::TickTimes(&metrics.0))
        );
        assert_eq!(
            stats.get_attributes(["unknown", "averageTickTime"]),
            [("averageTickTime", StatisticValue::AverageTickTime(6.25))]
        );
        assert_eq!(stats.get_mbean_info()[1].java_type, "long");
        assert!(
            stats
                .get_mbean_info()
                .iter()
                .all(|attribute| attribute.readable && !attribute.writable)
        );
        assert!(stats.set_attributes(&[]).is_empty());
        Ok::<_, ()>(())
    })
    .unwrap();
}

#[test]
fn event_reader_accepts_gson_lenient_stream() -> std::io::Result<()> {
    let json =
        "\u{feff} )]}'\n // header\n {value => 'a'} # comment\n [TRUE;null,,bare,] /* end */";
    let mut events = JsonEventLogReader::<serde_json::Value, _>::create(json.as_bytes());
    assert_eq!(events.read_next()?, Some(serde_json::json!({"value": "a"})));
    assert_eq!(
        events.read_next()?,
        Some(serde_json::json!([true, null, null, "bare", null]))
    );
    assert_eq!(events.read_next()?, None);
    Ok(())
}

#[test]
fn debug_target_packet_payload_uses_canvas_coordinate_and_entity_encodings() {
    let update = DebugSubscription::VillageSections.empty_update();
    let mut output = Vec::new();
    DebugPacket::Chunk(ChunkPos::new(-2, 1), update.clone())
        .encode_payload(&mut output)
        .unwrap();
    assert_eq!(output, [0, 0, 0, 1, 255, 255, 255, 254, 10, 0]);
    output.clear();
    DebugPacket::Entity(300, update)
        .encode_payload(&mut output)
        .unwrap();
    assert_eq!(output, [172, 2, 10, 0]);
}

#[cfg(target_os = "linux")]
#[test]
fn log_compression_refuses_a_locked_raw_file() -> std::io::Result<()> {
    use nix::{
        fcntl::{FcntlArg, fcntl},
        libc,
    };
    let path = tempfile::tempdir()?;
    let directory = EventLogDirectory::open(path.path(), ".log")?;
    let raw = directory.create_new_file(LogDate::new(2026, 12, 14).unwrap())?;
    let mut holder = raw.open_channel()?;
    holder.write_all(b"active")?;
    let lock = libc::flock {
        l_type: libc::F_WRLCK as _,
        l_whence: libc::SEEK_SET as _,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    fcntl(&holder, FcntlArg::F_OFD_SETLK(&lock))?;
    assert!(raw.compress().is_err());
    assert_eq!(std::fs::read(&raw.path)?, b"active");
    assert!(!raw.path.with_extension("log.gz").exists());
    drop(holder);
    assert!(raw.compress()?.path.exists());
    Ok(())
}

#[test]
fn event_writer_matches_gson_escaping_and_null_fields() -> std::io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("events.log");
    let log = JsonEventLog::open(&path)?;
    log.write(&serde_json::json!({"value": "<a>\n", "optional": null, "array": [null]}))?;
    assert_eq!(
        std::fs::read_to_string(path)?,
        concat!(r#"{"value":"\u003ca\u003e\n","array":[null]}"#, "\n")
    );
    Ok(())
}
