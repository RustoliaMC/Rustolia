use super::{
    nbt::{visitors::*, *},
    resources::{DependantName, Identifier, ResourceKey, fixed},
    server::{
        commands::*,
        gui::*,
        level::{progress::*, *},
        network::{config::*, text_filter::*},
    },
    tags::*,
};
use std::{cell::Cell, fmt::Write};

fn id(path: &str) -> Identifier {
    Identifier::parse(path).unwrap()
}

fn compound<const N: usize>(entries: [(&str, Tag); N]) -> Tag {
    Tag::Compound(entries.into_iter().collect())
}

#[test]
fn collect_to_tag_preserves_mixed_list_and_literal_wrapper() {
    let input = Tag::List(vec![
        Tag::Byte(-4),
        compound([("", Tag::Int(2))]),
        compound([("name", Tag::String("third".into()))]),
        Tag::List(vec![Tag::Long(9)]),
    ]);
    let mut collector = CollectToTag::default();
    assert_eq!(visit_stream(&input, &mut collector), ValueResult::Continue);
    assert_eq!(collector.into_result(), Some(input));
    let mut collector = CollectToTag::default();
    visit_stream(&Tag::End, &mut collector);
    assert_eq!(collector.into_result(), Some(Tag::End));
}

#[test]
fn collect_fields_keeps_selected_subtrees_and_reports_missing() {
    let input = compound([
        (
            "nested",
            compound([
                ("payload", compound([("outside", Tag::Long(2))])),
                ("wrong", Tag::Int(4)),
            ]),
        ),
        ("ignored", Tag::Byte(4)),
        ("duplicate", Tag::Int(6)),
    ]);
    let selectors = [
        FieldSelector::new(["nested"], TagType::Compound, "payload"),
        FieldSelector::new(["nested"], TagType::Byte, "wrong"),
        FieldSelector::new(Vec::<String>::new(), TagType::Int, "duplicate"),
        FieldSelector::new(Vec::<String>::new(), TagType::Int, "duplicate"),
    ];
    let mut collector = CollectFields::new(&selectors);
    assert_eq!(visit_stream(&input, &mut collector), ValueResult::Continue);
    assert_eq!(collector.missing_field_count(), 2);
    assert_eq!(
        collector.into_result(),
        Some(compound([
            (
                "nested",
                compound([("payload", compound([("outside", Tag::Long(2))]))])
            ),
            ("duplicate", Tag::Int(6)),
        ]))
    );
    let mut visitor = CollectFields::new(&[]);
    assert_eq!(visit_stream(&Tag::Int(1), &mut visitor), ValueResult::Halt);
    assert!(visitor.result().is_none());
}

#[test]
fn skip_fields_preserves_canvas_frame_behavior() {
    let input = compound([
        ("secret", Tag::Int(8)),
        (
            "unmatched",
            compound([
                ("secret", Tag::Int(9)),
                ("secret_string", Tag::String("x".into())),
            ]),
        ),
        (
            "target",
            compound([("item", Tag::Long(3)), ("secret", Tag::Int(7))]),
        ),
    ]);
    let mut visitor = SkipFields::new(&[
        FieldSelector::new(Vec::<String>::new(), TagType::Int, "secret"),
        FieldSelector::new(["target"], TagType::Long, "item"),
    ]);
    assert_eq!(visit_stream(&input, &mut visitor), ValueResult::Continue);
    assert_eq!(
        visitor.into_result(),
        Some(compound([
            (
                "unmatched",
                compound([("secret_string", Tag::String("x".into()))])
            ),
            ("target", compound([("secret", Tag::Int(7))])),
        ]))
    );
}

#[test]
fn stream_break_closes_current_container_and_halt_closes_none() {
    struct Recorder {
        events: Vec<&'static str>,
        halt: bool,
    }
    impl StreamTagVisitor for Recorder {
        fn visit_value(&mut self, _: &Tag) -> ValueResult {
            self.events.push("value");
            if self.halt {
                ValueResult::Halt
            } else {
                ValueResult::Break
            }
        }
        fn visit_container_end(&mut self) -> ValueResult {
            self.events.push("end");
            ValueResult::Continue
        }
        fn visit_element(&mut self, _: TagType, index: usize) -> EntryResult {
            if index == 0 {
                EntryResult::Skip
            } else {
                EntryResult::Enter
            }
        }
    }
    let input = compound([
        (
            "list",
            Tag::List(vec![Tag::Int(1), Tag::Int(2), Tag::Int(3)]),
        ),
        ("tail", Tag::Byte(0)),
    ]);
    let mut recorder = Recorder {
        events: vec![],
        halt: false,
    };
    assert_eq!(visit_stream(&input, &mut recorder), ValueResult::Continue);
    assert_eq!(recorder.events, ["value", "end", "value", "end"]);
    let mut recorder = Recorder {
        events: vec![],
        halt: true,
    };
    assert_eq!(visit_stream(&input, &mut recorder), ValueResult::Halt);
    assert_eq!(recorder.events, ["value"]);
}

#[test]
fn nbt_depth_and_pretty_collection_limits() {
    let deep = (0..=MAX_STREAM_DEPTH).fold(Tag::Int(1), |tag, _| Tag::List(vec![tag]));
    let mut collector = CollectToTag::default();
    assert_eq!(visit_stream(&deep, &mut collector), ValueResult::Halt);
    assert!(collector.result().is_none());
    let output = TextComponentTagVisitor::new("").visit(&deep);
    assert_eq!(output.plain_text().matches('[').count(), MAX_TEXT_DEPTH + 1);
    assert!(
        output
            .0
            .iter()
            .any(|span| span.text == "<...>" && span.color == Some(Color::Gray))
    );
    let output = TextComponentTagVisitor::new("")
        .visit(&Tag::ByteArray(vec![-1; 129]))
        .plain_text();
    assert_eq!(output.matches("-1b").count(), 128);
    assert!(output.ends_with(",<...>]"));
    let output = TextComponentTagVisitor::new("")
        .visit(&Tag::List(vec![Tag::Int(3); 129]))
        .plain_text();
    assert_eq!(output.matches('3').count(), 129);
}

#[test]
fn pretty_nbt_preserves_indentation_sorting_quoting_and_colors() {
    let input = compound([
        ("z", Tag::List(vec![Tag::Int(1), Tag::Float(2.0)])),
        (
            "a a",
            Tag::List(vec![Tag::String("double\" and single'\n\u{b}".into())]),
        ),
    ]);
    let output = TextComponentTagVisitor::styled("  ", true, true).visit(&input);
    assert_eq!(
        output.plain_text(),
        "{\n  \"a a\": [\n    'double\" and single\\'\\n\\x0B'\n  ],\n  z: [1, 2.0f]\n}"
    );
    for (text, color) in [
        ("a a", Color::Aqua),
        ("f", Color::Red),
        ("2.0", Color::Gold),
    ] {
        assert!(output.0.contains(&Span {
            text: text.into(),
            color: Some(color)
        }));
    }
    assert_eq!(
        TextComponentTagVisitor::new("")
            .visit(&Tag::Double(f64::from_bits(1)))
            .plain_text(),
        "4.9E-324d"
    );
}

#[test]
fn tag_builder_preserves_order_requirements_duplicates_and_replace() {
    let mut builder = TagBuilder::create();
    builder
        .add_element(id("stone"))
        .add_optional_element(id("stone"))
        .add_tag(id("wool"))
        .add_optional_tag(id("wool"))
        .set_replace(true);
    assert!(builder.should_replace());
    let snapshot = builder.build();
    assert_eq!(
        snapshot
            .iter()
            .map(|entry| (entry.is_tag, entry.required))
            .collect::<Vec<_>>(),
        [(false, true), (false, false), (true, true), (true, false)]
    );
    builder.add_element(id("stone"));
    assert_eq!(snapshot.len(), 4);
    assert_eq!(builder.build().len(), 5);
}

#[test]
fn every_canvas_tag_matches_reference_fingerprint() {
    let registries = [
        biome::ALL,
        feature::ALL,
        flat_level_generator_preset::ALL,
        game_event::ALL,
        instrument::ALL,
        poi_type::ALL,
        potion::ALL,
        structure::ALL,
        timeline::ALL,
        world_preset::ALL,
    ];
    let mut snapshot = String::new();
    for (name, tag) in registries.into_iter().flatten() {
        writeln!(snapshot, "{name} {} {}", tag.registry, tag.location).unwrap();
    }
    for (name, pair) in block_item::ALL {
        for tag in [&pair.block, &pair.item] {
            writeln!(snapshot, "{name} {} {}", tag.registry, tag.location).unwrap();
        }
    }
    // FNV-1a over the declarations in the pinned Java sources, including registry and location.
    let fingerprint = snapshot
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    assert_eq!(snapshot.lines().count(), 309);
    assert_eq!(fingerprint, TAG_FINGERPRINT);
}

#[test]
fn dependant_name_accepts_mappers_and_fixed_values() {
    let key = ResourceKey::<()>::new(id("worldgen/biome"), id("test:flat"));
    let mapper = |key: &ResourceKey<()>| key.location.to_string();
    assert_eq!(mapper.get(&key), "test:flat");
    assert_eq!(fixed(9).get(&key), 9);
    assert!(Identifier::parse("test:UPPER").is_none());
    assert!(Identifier::parse("..:stone").is_none());
}

#[test]
fn column_positions_pack_signed_halves_and_floor_chunks() {
    let position = ColumnPos {
        x: i32::MIN,
        z: i32::MAX,
    };
    assert_eq!(position.to_long() as u64, 0x7fff_ffff_8000_0000);
    assert_eq!(ColumnPos::get_x(position.to_long()), position.x);
    assert_eq!(ColumnPos::get_z(position.to_long()), position.z);
    assert_eq!(
        ColumnPos { x: -1, z: -17 }.to_chunk_pos(),
        ChunkPos { x: -1, z: -2 }
    );
    assert_eq!(ParticleStatus::from_id(-1), ParticleStatus::Minimal);
}

#[test]
fn level_load_progress_uses_canvas_weights_and_zero_total() {
    use Stage::*;
    let mut progress = LevelLoadProgressTracker::new(true);
    progress.start(StartServer, 100);
    assert_eq!(progress.get(), 0.0);
    progress.start(LoadInitialChunks, 41);
    assert_eq!(progress.get(), 0.1);
    progress.update(LoadInitialChunks, 1, 2);
    assert_eq!(progress.get(), 0.305);
    progress.update(LoadInitialChunks, 100, 0);
    assert_eq!(progress.get(), 0.1);
    progress.finish(LoadInitialChunks);
    progress.start(LoadPlayerChunks, 99);
    assert_eq!(progress.get(), 0.51);
    progress.update(LoadPlayerChunks, 1, 2);
    assert_eq!(progress.get(), 0.755);
    progress.finish(LoadPlayerChunks);
    assert_eq!(progress.get(), 1.0);
    let mut dedicated = LevelLoadProgressTracker::new(false);
    dedicated.start(LoadInitialChunks, 0);
    dedicated.finish(LoadInitialChunks);
    dedicated.start(LoadPlayerChunks, 20);
    dedicated.update(LoadPlayerChunks, 0, 20);
    assert_eq!(dedicated.get(), 1.0);
}

#[test]
fn logging_load_listener_closes_and_grid_has_bounds() {
    use Stage::*;
    let clock = Cell::new(0);
    let mut log = Vec::new();
    let mut listener =
        LoggingLevelLoadListener::new(false, None, || clock.get(), |entry| log.push(entry));
    listener.start(PrepareGlobalSpawn, 0);
    listener.start(LoadInitialChunks, 10);
    listener.update(LoadInitialChunks, 1, 10);
    clock.set(500);
    listener.update(LoadInitialChunks, 1, 10);
    listener.finish(LoadInitialChunks);
    listener.start(LoadPlayerChunks, 49);
    assert_eq!(
        log,
        [
            LoadLog::SelectingSpawn(None),
            LoadLog::PersistentChunks {
                total: 10,
                dimension: None
            },
            LoadLog::PreparingSpawn(55),
            LoadLog::Prepared(500)
        ]
    );
    let mut grid = ChunkStatusGrid::new(1);
    grid.move_to(id("overworld"), ChunkPos { x: -1, z: 0 });
    assert!(!grid.set(-1, 1, 1));
    assert!(!grid.set(3, 1, 1));
    assert!(grid.set(2, 2, 2));
    assert_eq!(grid.get(2, 2), Some(&2));
    grid.move_to(id("the_nether"), ChunkPos { x: -1, z: 0 });
    assert_eq!(grid.get(2, 2), None);
}

#[test]
fn demo_reminder_and_headless_gui_lifecycle() {
    let mut mode = DemoMode::default();
    let mut events = Vec::new();
    for _ in 0..21 {
        mode.tick(0, |event| events.push(event));
    }
    mode.tick(120_500, |event| events.push(event));
    assert!(mode.allow_interaction(|_| panic!("still playable")));
    for tick in 120_501..=120_601 {
        mode.tick(tick, |_| {});
    }
    assert!(!mode.allow_interaction(|event| events.push(event)));
    assert_eq!(
        events,
        [
            DemoMessage::Intro,
            DemoMessage::Hint(4),
            DemoMessage::Reminder
        ]
    );
    let count = Cell::new(0);
    let mut gui = MinecraftServerGui::default();
    gui.on_close(|| count.set(count.get() + 1));
    assert!(gui.start());
    gui.print("\x1b[33mhello\x1b[0m\n");
    assert_eq!(gui.console(), "hello\n");
    assert!(gui.submit_command("  list ", |command| assert_eq!(command, "list")));
    gui.window_closing(|| {
        assert_eq!(count.get(), 0);
        count.set(10);
    });
    gui.close();
    assert_eq!(count.get(), 11);
}

#[test]
fn stats_wraps_256_samples_and_tracks_both_tick_time_and_memory() {
    let mut stats = StatsComponent::default();
    for tick in 0..257 {
        stats.tick(StatsSample {
            used_bytes: tick * 1_048_576,
            max_bytes: 512 * 1_048_576,
            free_bytes: 256 * 1_048_576,
            average_tick_ns: 1_000_000 + tick * 1000,
            tps: [20.02, 21.5, 19.877],
        });
    }
    assert_eq!(stats.history().len(), 256);
    assert_eq!(stats.history().next().unwrap().average_tick_ns, 1_001_000);
    assert_eq!(stats.graph()[255], 50);
    assert_eq!(
        stats.latest().unwrap().messages(),
        [
            "Memory use: 256 mb (50% free)",
            "Avg tick: 1.256 ms",
            "TPS from last 1m, 5m, 15m: 20.0, *20.0, 19.88",
        ]
    );
    stats.close();
    stats.tick(StatsSample::default());
    assert_eq!(stats.graph()[255], 50);
}

#[test]
fn text_filter_uses_utf16_indices_and_rejects_transport_failures() {
    struct Transport;
    impl FilterTransport for Transport {
        fn post(&self, request: Request<'_>) -> Result<Response, RequestFailed> {
            assert_eq!(request.connect_timeout_ms, 15_000);
            assert!(matches!(
                request.authorization,
                Authorization::BasicKey("key")
            ));
            if request.endpoint.ends_with("join") || request.endpoint.ends_with("leave") {
                return Ok(Response::NoContent);
            }
            if request
                .fields
                .iter()
                .any(|(key, value)| *key == "text" && matches!(value, Field::Text("a💡z")))
            {
                Ok(Response::Legacy(LegacyResponse {
                    response: false,
                    hashed: Some("a##z".into()),
                    hashes: Some(vec![1, 2]),
                }))
            } else {
                Err(RequestFailed)
            }
        }
    }
    let backend =
        Backend::Legacy(LegacyTextFilter::new("https://example.com/a", "key".into()).unwrap());
    let filter = ServerTextFilter::new(backend, IgnoreStrategy::Never, Transport, 1).unwrap();
    let mut context = filter.create_context(Profile {
        id: "id".into(),
        name: "player".into(),
    });
    context.join();
    let messages = context.process_message_bundle(&["a💡z", "", "reject"]);
    assert_eq!(
        messages
            .iter()
            .map(FilteredText::filtered)
            .collect::<Vec<_>>(),
        [Some("a##z".into()), Some(String::new()), None]
    );
    context.leave();
    filter.close();
    assert_eq!(
        context.process_stream_message("a💡z").mask,
        FilterMask::FullyFiltered
    );
    assert_eq!(
        IgnoreStrategy::select(0).parse_mask("💡", &[0, 1]),
        FilterMask::FullyFiltered
    );
    assert_eq!(
        IgnoreStrategy::select(1).parse_mask("ok", &[1]),
        FilterMask::FullyFiltered
    );
    assert_eq!(
        IgnoreStrategy::Never.parse_mask("ok", &[-1]),
        FilterMask::FullyFiltered
    );
}

#[test]
fn safety_events_and_filter_version_defaults() {
    let legacy = FilterConfig::parse(
        0,
        r#"{"apiServer":"https://example.com/root","apiKey":"key"}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(legacy.max_concurrent_requests, 7);
    let Backend::Legacy(legacy) = legacy.backend else {
        panic!("legacy version");
    };
    assert_eq!(legacy.chat_endpoint, "https://example.com/v1/chat");
    assert_eq!(legacy.room_id, "Java:Chat");
    let safety = PlayerSafetyServiceTextFilter::new(String::new(), ["drop".into()].into());
    let result = |filtered, events| {
        Some(SafetyResult {
            filtered,
            events,
            redacted_text_indices: vec![0],
        })
    };
    assert_eq!(
        safety.filter(
            IgnoreStrategy::Never,
            "a",
            result(Some(false), vec!["drop".into()])
        ),
        FilterMask::PassThrough
    );
    assert_eq!(
        safety.filter(
            IgnoreStrategy::Never,
            "a",
            result(None, vec!["drop".into()])
        ),
        FilterMask::FullyFiltered
    );
    assert_eq!(
        safety.filter(IgnoreStrategy::Never, "a", result(None, vec![])),
        FilterMask::Partial(vec![0])
    );
    assert_eq!(
        safety.filter(IgnoreStrategy::Never, "a", None),
        FilterMask::FullyFiltered
    );
}

#[test]
fn configuration_tasks_emit_exact_ids_and_respect_supplier_cancellation() {
    let packets = &mut Vec::new();
    let join = JoinWorldTask;
    assert_eq!(join.task_type(), "minecraft:join_world");
    assert_eq!(
        join.start(&mut |packet| packets.push(packet)),
        TaskStart::Sent
    );
    let next = Cell::new(None);
    let conduct = ServerCodeOfConductConfigurationTask::new(|| next.take());
    assert_eq!(conduct.task_type(), "minecraft:server_code_of_conduct");
    assert_eq!(
        conduct.start(&mut |packet| packets.push(packet)),
        TaskStart::Skipped
    );
    next.set(Some("Follow the rules".into()));
    assert_eq!(
        conduct.start(&mut |packet| packets.push(packet)),
        TaskStart::Sent
    );
    assert_eq!(
        packets,
        &[
            ConfigurationPacket::FinishConfiguration,
            ConfigurationPacket::CodeOfConduct("Follow the rules".into())
        ]
    );
}

const TAG_FINGERPRINT: u64 = 0x893f_90a5_254f_abc6;

#[derive(Default)]
struct Runtime {
    feedback: Vec<Feedback>,
    permission: Option<Permission>,
    chase: Option<ChaseMode>,
    player: Option<Player>,
    tracker: WardenSpawnTracker,
    pack: Option<PackPacket>,
    port: Option<u16>,
}

impl CommandRuntime for Runtime {
    fn permission(&self) -> Permission {
        self.permission.unwrap_or(Permission::Everyone)
    }
    fn feedback(&mut self, feedback: Feedback) {
        self.feedback.push(feedback);
    }
    fn source_player(&self) -> Option<Player> {
        self.player.clone()
    }
    fn chase_mode(&self) -> Option<ChaseMode> {
        self.chase
    }
    fn start_chase(&mut self, mode: ChaseMode, host: &str, port: u16, interval_ms: u64) -> bool {
        assert_eq!((host, port, interval_ms), ("localhost", 10000, 100));
        self.chase = Some(mode);
        true
    }
    fn stop_chase(&mut self, _: ChaseMode) {
        self.chase = None;
    }
    fn compute_float(
        &mut self,
        source: LootContextSource,
        provider: &str,
    ) -> Result<Result<f32, String>, CommandError> {
        assert_eq!(source, LootContextSource::Block([1, 2, 3]));
        assert_eq!(provider, "provider");
        Ok(Ok(-1.25))
    }
    fn compute_integer(
        &mut self,
        _: LootContextSource,
        _: &str,
    ) -> Result<Result<i32, String>, CommandError> {
        Ok(Ok(3))
    }
    fn is_return_run(&self) -> bool {
        false
    }
    fn is_tracing(&self) -> bool {
        false
    }
    fn trace_functions(&mut self, _: &str, _: Permission) -> Result<i32, CommandError> {
        Ok(0)
    }
    fn queue_config(&mut self, _: ConfigAction<'_>) -> bool {
        false
    }
    fn queue_mob_spawn(&mut self, _: &'static str, _: BlockPos) -> Result<i32, CommandError> {
        Ok(1)
    }
    fn source_is_mob(&self) -> bool {
        true
    }
    fn queue_path(
        &mut self,
        _: BlockPos,
        completed: fn(PathOutcome) -> Result<Feedback, CommandError>,
    ) -> Result<i32, CommandError> {
        self.feedback(completed(PathOutcome::Reached)?);
        Ok(1)
    }
    fn queue_player_actions(
        &mut self,
        targets: &[Player],
        action: PlayerAction<'_>,
        key: &'static str,
    ) -> Result<i32, CommandError> {
        if let PlayerAction::Warden(action) = action {
            action.apply(&mut self.tracker);
        }
        if let Some(feedback) = tracked_feedback(key, targets) {
            self.feedback(feedback);
        }
        Ok(1)
    }
    fn queue_profile(&mut self, _: ProfileQuery) -> Result<i32, CommandError> {
        Ok(1)
    }
    fn start_jfr(&mut self) -> bool {
        true
    }
    fn stop_jfr(&mut self) -> Result<(String, String), String> {
        Ok(("test.jfr".into(), "/test.jfr".into()))
    }
    fn running_in_ide(&self) -> bool {
        false
    }
    fn is_published(&self) -> bool {
        self.port.is_some()
    }
    fn published_port(&self) -> Option<u16> {
        self.port
    }
    fn available_port(&mut self) -> u16 {
        43210
    }
    fn publish_lan(&mut self, _: bool, port: u16) -> bool {
        self.port = Some(port);
        true
    }
    fn unpublish(&mut self) -> bool {
        self.port.take().is_some()
    }
    fn broadcast_resource_pack(&mut self, packet: PackPacket) {
        self.pack = Some(packet);
    }
    fn queue_armor_trims(
        &mut self,
        _: &Player,
        _: Option<&Identifier>,
    ) -> Result<i32, CommandError> {
        Ok(1)
    }
}

fn literals(input: &[&str]) -> Vec<Input> {
    input
        .iter()
        .map(|node| Input::Literal((*node).into()))
        .collect()
}

#[test]
fn command_specs_cover_all_roots_and_validated_branches() {
    assert_eq!(SPECS.len(), 52);
    let roots: std::collections::BTreeSet<_> = SPECS
        .iter()
        .filter_map(|spec| match spec.path.first() {
            Some(Segment::Literal(name)) => Some(*name),
            _ => None,
        })
        .collect();
    assert_eq!(roots.len(), 15);
    assert_eq!(
        SPECS
            .iter()
            .filter(|spec| spec.handler == Handler::DebugMobSpawn)
            .count(),
        MOB_CATEGORIES.len()
    );
    let mut runtime = Runtime::default();
    assert!(dispatch(&mut runtime, &literals(&["publish"])).is_err());
    runtime.permission = Some(Permission::Owners);
    assert_eq!(
        dispatch(&mut runtime, &literals(&["debug", "start"])),
        Ok(0)
    );
    assert_eq!(dispatch(&mut runtime, &literals(&["perf", "stop"])), Ok(0));
    assert_eq!(
        dispatch(&mut runtime, &literals(&["chase", "follow"])),
        Ok(0)
    );
    assert_eq!(runtime.chase, Some(ChaseMode::Following));
    assert_eq!(dispatch(&mut runtime, &literals(&["chase", "stop"])), Ok(0));
    assert_eq!(runtime.chase, None);
    assert_eq!(dispatch(&mut runtime, &literals(&["publish"])), Ok(43210));
    assert_eq!(
        dispatch(&mut runtime, &literals(&["publish"]))
            .unwrap_err()
            .0
            .text,
        "commands.publish.alreadyPublished.lan"
    );
    assert_eq!(dispatch(&mut runtime, &literals(&["unpublish"])), Ok(1));
}

#[test]
fn compute_floors_scaled_float_but_compares_with_original() {
    let mut runtime = Runtime {
        permission: Some(Permission::Gamemasters),
        ..Runtime::default()
    };
    let input = [
        Input::Literal("compute".into()),
        Input::Literal("block".into()),
        Input::Block([1, 2, 3]),
        Input::Literal("float".into()),
        Input::Resource {
            id: Some(id("provider")),
            value: "provider".into(),
        },
        Input::Float(2.0),
    ];
    assert_eq!(dispatch(&mut runtime, &input), Ok(-3));
    let message = &runtime.feedback[0].message;
    assert_eq!(message.text, "command.compute.result.named.rounded");
    assert_eq!(message.args, ["minecraft:provider", "-1.25", "-3"]);
    assert_eq!(
        compute_float(None, Ok(2.0), 0.0).unwrap().1.text,
        "command.compute.result.unnamed.rounded"
    );
    assert_eq!(
        compute_float(None, Ok(f32::INFINITY), 0.0)
            .unwrap_err()
            .0
            .args,
        ["Infinity"]
    );
    assert_eq!(
        compute_integer(None, Err("division by zero".into()))
            .unwrap_err()
            .0
            .text,
        "command.compute.result.unnamed.invalid"
    );
}

#[test]
fn warden_tracker_set_preserves_timers_clear_resets_and_range_is_enforced() {
    let mut runtime = Runtime {
        permission: Some(Permission::Gamemasters),
        player: Some(Player {
            id: [1; 16],
            display_name: "Player".into(),
        }),
        tracker: WardenSpawnTracker {
            ticks_since_last_warning: 10,
            cooldown_ticks: 15,
            warning_level: 1,
        },
        ..Runtime::default()
    };
    let mut input = literals(&["warden_spawn_tracker", "set"]);
    input.push(Input::Integer(5));
    assert!(dispatch(&mut runtime, &input).is_err());
    input[2] = Input::Integer(4);
    assert_eq!(dispatch(&mut runtime, &input), Ok(1));
    assert_eq!(runtime.tracker.warning_level, 4);
    assert_eq!(runtime.tracker.cooldown_ticks, 15);
    assert_eq!(
        runtime.feedback[0].message.text,
        "commands.warden_spawn_tracker.set.success.single"
    );
    assert_eq!(
        dispatch(&mut runtime, &literals(&["warden_spawn_tracker", "clear"])),
        Ok(1)
    );
    assert_eq!(runtime.tracker, WardenSpawnTracker::default());
}

#[test]
fn pack_push_uses_java_name_uuid_and_pop_requires_uuid() {
    let mut runtime = Runtime {
        permission: Some(Permission::Gamemasters),
        ..Runtime::default()
    };
    let mut input = literals(&["serverpack", "push"]);
    input.push(Input::Text("abc".into()));
    assert_eq!(dispatch(&mut runtime, &input), Ok(0));
    let uuid = [
        0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x3f, 0xb0, 0x96, 0x96, 0x3f, 0x7d, 0x28, 0xe1, 0x7f,
        0x72,
    ];
    assert_eq!(
        runtime.pack,
        Some(PackPacket::Push {
            uuid,
            url: "abc".into(),
            hash: String::new(),
            required: false
        })
    );
    let mut input = literals(&["serverpack", "pop"]);
    assert!(dispatch(&mut runtime, &input).is_err());
    input.push(Input::Uuid(uuid));
    assert_eq!(dispatch(&mut runtime, &input), Ok(0));
    assert_eq!(runtime.pack, Some(PackPacket::Pop(uuid)));
}

#[test]
fn look_at_players_keep_entity_anchor_and_mobs_receive_resolved_position() {
    #[derive(Default)]
    struct World {
        entity: Option<(EntityId, Anchor, EntityId, Anchor)>,
        position: Option<(EntityId, Anchor, Vec3)>,
    }
    impl LookAtWorld for World {
        fn is_server_player(&self, target: EntityId) -> bool {
            target == [1; 16]
        }
        fn anchor_position(&self, _: EntityId, anchor: Anchor) -> Option<Vec3> {
            assert_eq!(anchor, Anchor::Eyes);
            Some([1.0, 2.0, 3.0])
        }
        fn look_at_entity(
            &mut self,
            target: EntityId,
            source: Anchor,
            entity: EntityId,
            anchor: Anchor,
        ) {
            self.entity = Some((target, source, entity, anchor));
        }
        fn look_at_position(&mut self, target: EntityId, source: Anchor, position: Vec3) {
            self.position = Some((target, source, position));
        }
    }
    let mut world = World::default();
    let look = LookAt::Entity {
        entity: [4; 16],
        anchor: Anchor::Eyes,
    };
    assert!(look.perform(&mut world, Anchor::Feet, [1; 16]));
    assert_eq!(
        world.entity,
        Some(([1; 16], Anchor::Feet, [4; 16], Anchor::Eyes))
    );
    assert!(look.perform(&mut world, Anchor::Feet, [2; 16]));
    assert_eq!(
        world.position,
        Some(([2; 16], Anchor::Feet, [1.0, 2.0, 3.0]))
    );
}

#[test]
fn trace_and_trim_layout() {
    let mut tracer = DebugTracer::default();
    tracer.call(0, &id("test:run"), 1);
    tracer.command(1, "say test");
    tracer.returned(1, "say test", 1);
    tracer.system_message("test");
    assert_eq!(
        tracer.output(),
        "    [F] test:run size=1\n        [C] say test -> 1\n            [M] test\n"
    );
    let grid = TrimGrid::in_front_of([16, 5, -16], [1, 0]);
    assert_eq!(grid.chunk_bounds(3, 4), [0, 1, -1, 0]);
    assert_eq!(grid.stand(2, 1, 0).position, [21.5, 11.5, -5.5]);
    assert!(grid.stand(0, 0, 1).invisible);
}

#[test]
fn armor_display_sorts_registry_entries_and_ignores_unsuitable_items() {
    let grid = TrimGrid::in_front_of([0, 0, 0], [0, 1]);
    let display = ArmorTrimDisplay::new(
        grid,
        vec![id("dune"), id("custom:pattern"), id("sentry")],
        vec![id("gold"), id("iron")],
        [
            TrimItem {
                item: id("iron_helmet"),
                asset: Some(id("iron")),
                slot: EquipmentSlot::Head,
            },
            TrimItem {
                item: id("stick"),
                asset: None,
                slot: EquipmentSlot::Other,
            },
        ],
    );
    let stands = display.stands().collect::<Vec<_>>();
    assert_eq!(stands.len(), 6);
    assert_eq!(stands[0].pattern, &id("custom:pattern"));
    assert_eq!(stands[1].pattern, &id("sentry"));
    assert_eq!(stands[0].material, &id("iron"));
    assert_eq!(stands[3].material, &id("gold"));
    assert_eq!(stands[1].stand.position, [0.5, 0.5, 15.5]);
}

#[test]
fn configuration_debug_commands_find_current_listener_and_report_missing() {
    struct Connections {
        current: Vec<EntityId>,
        returned: Option<EntityId>,
    }
    impl ConfigurationConnections for Connections {
        fn switch_to_config(&mut self, player: &Player) {
            self.current.push(player.id);
        }
        fn config_owner_ids(&self) -> impl IntoIterator<Item = EntityId> {
            self.current.iter().copied()
        }
        fn return_to_world(&mut self, id: EntityId) {
            self.returned = Some(id);
            self.current.retain(|value| *value != id);
        }
        fn show_config_dialog(&mut self, _: EntityId, _: &str) {}
    }
    let mut connections = Connections {
        current: vec![],
        returned: None,
    };
    let player = Player {
        id: [1; 16],
        display_name: "Player".into(),
    };
    let result = ConfigAction::Switch(&player)
        .perform(&mut connections)
        .unwrap();
    assert_eq!(
        result.message.text,
        "Switched player Player(01010101-0101-0101-0101-010101010101) to config mode"
    );
    assert!(
        config_target_suggestions(&connections).contains("01010101-0101-0101-0101-010101010101")
    );
    assert!(
        ConfigAction::Return(player.id)
            .perform(&mut connections)
            .is_none()
    );
    assert_eq!(connections.returned, Some(player.id));
    assert!(
        ConfigAction::ShowDialog {
            target: player.id,
            dialog: "dialog"
        }
        .perform(&mut connections)
        .unwrap()
        .failure
    );
}

#[test]
fn canvas_command_selection_preserves_disabled_and_development_only_commands() {
    let dedicated = CanvasCommandSelection {
        dedicated: true,
        ..CanvasCommandSelection::default()
    };
    assert!(dedicated.includes(Handler::DialogShow));
    assert!(!dedicated.includes(Handler::DebugConfig));
    assert!(!dedicated.includes(Handler::Publish));
    let developer = CanvasCommandSelection {
        running_in_ide: true,
        ..dedicated
    };
    assert!(developer.includes(Handler::DebugConfig));
    assert!(developer.includes(Handler::WardenSet));
    assert!(!developer.includes(Handler::ComputeFloat));
    assert!(!developer.includes(Handler::PerfStop));
    let integrated = CanvasCommandSelection {
        integrated: true,
        ..CanvasCommandSelection::default()
    };
    let mut runtime = Runtime {
        permission: Some(Permission::Owners),
        ..Runtime::default()
    };
    let input = literals(&["publish"]);
    assert!(dispatch_canvas(&mut runtime, &input, dedicated).is_err());
    assert_eq!(dispatch_canvas(&mut runtime, &input, integrated), Ok(43210));
}
