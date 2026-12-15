use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde_json::json;

use crate::{
    chat::Component,
    nbt::{Compound, Tag, read_network, write_network},
    phys::Vec3,
};

use super::*;

fn id(path: &str) -> TestId {
    path.parse().unwrap()
}

fn world() -> MemoryGameTestWorld {
    let mut world = MemoryGameTestWorld::default();
    world
        .levels
        .insert(id("overworld"), MemoryTestLevel::default());
    world
        .levels
        .insert(id("the_nether"), MemoryTestLevel::default());
    world.templates.insert(
        id("sample:test_template"),
        TestTemplate {
            size: [3, 2, 4],
            blocks: BTreeMap::new(),
        },
    );
    world.templates.insert(
        id("empty"),
        TestTemplate {
            size: [1, 1, 1],
            blocks: BTreeMap::new(),
        },
    );
    world
}

fn data(required: bool) -> TestData {
    TestData::new(
        EnvironmentHolder::Reference(id("default")),
        id("sample:test_template"),
        4,
        0,
        required,
    )
}

fn function(data: TestData) -> Arc<GameTestInstance> {
    Arc::new(GameTestInstance::Function(FunctionGameTestInstance {
        data,
        function: id("sample:body"),
    }))
}

fn info(data: TestData) -> GameTestInfo {
    GameTestBatchFactory::direct(id("sample:case"), function(data))
}

fn execute_ticks(
    runner: &mut GameTestRunner,
    world: &mut MemoryGameTestWorld,
    functions: &TestFunctionRegistry,
    environments: &EnvironmentRegistry,
    reporter: &mut dyn TestReporter,
) {
    let mut ticker = GameTestTicker::default();
    for _ in 0..100 {
        if runner.is_stopped() {
            return;
        }
        ticker
            .tick(runner, world, functions, environments, reporter)
            .unwrap();
    }
    panic!("test run exceeded the tick budget");
}

#[derive(Default)]
struct RecordingReporter {
    passed: usize,
    failed: usize,
}
impl TestReporter for RecordingReporter {
    fn on_test_failed(&mut self, _test: &TestAttempt) {
        self.failed += 1;
    }
    fn on_test_success(&mut self, _test: &TestAttempt) {
        self.passed += 1;
    }
}

#[test]
fn test_data_defaults_and_validation_match_the_map_codec() {
    let minimal = json!({"environment":"default","structure":"sample:structure","max_ticks":23});
    let data = TestData::from_json(minimal.clone()).unwrap();
    assert!(data.required);
    assert_eq!(data.dimension, id("overworld"));
    assert_eq!(data.rotation, Rotation::None);
    assert_eq!(data.setup_ticks, 0);
    assert_eq!(data.max_attempts, 1);
    assert_eq!(data.required_successes, 1);
    assert!(!data.sky_access && !data.manual_only);
    assert_eq!(
        data.to_json().unwrap(),
        json!({"environment":"minecraft:default","structure":"sample:structure","max_ticks":23})
    );

    for (key, bad) in [
        ("max_ticks", json!(0)),
        ("setup_ticks", json!(-1)),
        ("max_attempts", json!(0)),
        ("required_successes", json!(0)),
        ("padding", json!(129)),
        ("padding", json!(-1)),
        ("rotation", json!("clockwise_180")),
        ("dimension", json!("Invalid:Dimension")),
        ("required", json!(null)),
    ] {
        let mut input = minimal.clone();
        input[key] = bad;
        assert!(TestData::from_json(input).is_err(), "{key}");
    }

    let mut data = data;
    data.padding = 129;
    assert!(data.to_nbt().is_err());
}

#[test]
fn test_data_round_trips_canvas_nbt_types_and_inline_holders() {
    let input = json!({
        "environment":{"type":"minecraft:all_of","definitions":["minecraft:default",{"type":"minecraft:weather","weather":"rain"}]},
        "dimension":"minecraft:the_nether","structure":"sample:fixture","max_ticks":16,
        "setup_ticks":2,"required":false,"rotation":"180","manual_only":true,
        "max_attempts":2,"required_successes":3,"sky_access":true,"padding":128
    });
    let data = TestData::from_json(input.clone()).unwrap();
    let compound = data.to_nbt().unwrap();
    assert_eq!(compound.get("max_ticks"), Some(&Tag::Int(16)));
    assert_eq!(compound.get("required"), Some(&Tag::Byte(0)));
    assert_eq!(compound.get("manual_only"), Some(&Tag::Byte(1)));
    assert_eq!(compound.get("rotation"), Some(&Tag::String("180".into())));
    let bytes = write_network(&Tag::Compound(compound.clone())).unwrap();
    let Tag::Compound(decoded) = read_network(&bytes, crate::nbt::Limits::default()).unwrap()
    else {
        panic!("expected compound");
    };
    assert_eq!(compound, decoded);
    assert_eq!(
        TestData::from_nbt(&decoded).unwrap().to_json().unwrap(),
        input
    );

    let mut compound = Compound::new();
    compound.insert("environment", Tag::String("default".into()));
    compound.insert("structure", Tag::String("sample:fixture".into()));
    compound.insert("max_ticks", Tag::Short(20));
    compound.insert("required", Tag::Int(0));
    assert!(!TestData::from_nbt(&compound).unwrap().required);
}

#[test]
fn environment_codecs_cover_all_registered_types() {
    let fixtures = [
        json!({"type":"minecraft:all_of","definitions":[]}),
        json!({"type":"minecraft:clock_time","clock":"minecraft:overworld","time":0}),
        json!({"type":"minecraft:difficulty","difficulty":"hard"}),
        json!({"type":"minecraft:function","setup":"sample:setup","teardown":"sample:teardown"}),
        json!({"type":"minecraft:function"}),
        json!({"type":"minecraft:game_rules","rules":{"minecraft:random_tick_speed":1,"minecraft:spawn_mobs":false}}),
        json!({"type":"minecraft:timeline_attributes","timelines":["sample:timeline"]}),
        json!({"type":"minecraft:weather","weather":"thunder"}),
    ];
    for fixture in fixtures {
        let environment = TestEnvironmentDefinition::from_json(fixture.clone()).unwrap();
        assert_eq!(environment.to_json().unwrap(), fixture);
        let nbt = environment.to_nbt().unwrap();
        assert_eq!(
            TestEnvironmentDefinition::from_nbt(&nbt)
                .unwrap()
                .to_json()
                .unwrap(),
            fixture
        );
    }

    for invalid in [
        json!({"type":"clock_time","clock":"overworld","time":-1}),
        json!({"type":"clock_time","clock":{},"time":6000}),
        json!({"type":"weather","weather":"storm"}),
        json!({"type":"function","setup":null}),
        json!({"type":"game_rules","rules":{"random_tick_speed":true}}),
        json!({"type":"game_rules","rules":{"spawn_mobs":1}}),
        json!({"type":"game_rules","rules":{"random_tick_speed":-1}}),
        json!({"type":"game_rules","rules":{"fake_rule":1}}),
    ] {
        assert!(TestEnvironmentDefinition::from_json(invalid).is_err());
    }
}

#[test]
fn environment_activation_restores_nested_state_in_reverse_order() {
    let mut world = world();
    let dim = id("overworld");
    let env = TestEnvironmentDefinition::from_json(json!({
        "type":"all_of","definitions":[
            {"type":"weather","weather":"rain"},
            {"type":"function","setup":"sample:first","teardown":"sample:last"},
            {"type":"weather","weather":"thunder"},
            {"type":"function","setup":"sample:second","teardown":"sample:third"},
            {"type":"clock_time","clock":"overworld","time":6000},
            {"type":"game_rules","rules":{"spawn_mobs":false}},
            {"type":"difficulty","difficulty":"hard"},
            {"type":"timeline_attributes","timelines":["sample:timeline"]}
        ]
    }))
    .unwrap();
    let environment = EnvironmentHolder::Direct(Arc::new(env));
    let active = EnvironmentActivation::activate(
        &environment,
        dim.clone(),
        &EnvironmentRegistry::new(),
        &mut world,
    )
    .unwrap();
    let level = &world.levels[&dim];
    assert_eq!(level.weather, Weather::Thunder);
    assert_eq!(level.difficulty, TestDifficulty::Hard);
    assert_eq!(level.rules[&id("spawn_mobs")], GameRuleValue::Bool(false));
    assert_eq!(level.timelines, [id("sample:timeline")]);
    assert_eq!(world.clocks[&id("overworld")], 6000);
    active.teardown(&mut world);
    let level = &world.levels[&dim];
    assert_eq!(level.weather, Weather::Clear);
    assert_eq!(level.difficulty, TestDifficulty::Normal);
    assert!(level.rules.is_empty() && level.timelines.is_empty());
    assert_eq!(world.clocks[&id("overworld")], 0);
    assert_eq!(
        world
            .functions
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>(),
        [
            id("sample:first"),
            id("sample:second"),
            id("sample:third"),
            id("sample:last")
        ]
    );
}

#[test]
fn instance_codec_flattens_test_data_and_specializes_function_fields() {
    let function = GameTestInstance::from_json(json!({
        "type":"function","function":"sample:body","environment":"default","max_ticks":1,"structure":"empty"
    })).unwrap();
    let encoded = json!({"type":"minecraft:function","function":"sample:body","environment":"minecraft:default","max_ticks":1,"structure":"minecraft:empty"});
    assert_eq!(function.to_json().unwrap(), encoded);
    assert_eq!(
        GameTestInstance::from_nbt(&function.to_nbt().unwrap())
            .unwrap()
            .to_json()
            .unwrap(),
        encoded
    );
    let block = GameTestInstance::from_json(json!({
        "type":"block_based","environment":"default","max_ticks":3,"structure":"empty"
    }))
    .unwrap();
    assert!(matches!(block, GameTestInstance::BlockBased(_)));
    assert!(block.to_json().unwrap().get("function").is_none());
}

#[test]
fn sequence_runs_scheduled_actions_first_and_checks_relative_tick_delays() {
    let mut world = world();
    let mut test = info(data(true));
    let mut environments = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environments);
    let function: TestFunction = Arc::new(|helper| {
        let stone = id("stone");
        let pos = [1, 0, 0];
        helper.run_at_tick_time(2, move |helper| {
            helper.set_block(pos, GameTestBlock::new(stone.clone()));
            Ok(())
        });
        let sequence = helper.start_sequence();
        let condition = sequence.then_trigger();
        sequence
            .then_execute(move |helper| condition.assert_triggered_this_tick(helper.tick()))
            .then_execute_for(2, move |helper| {
                helper.assert_block_present(&id("air"), pos)
            })
            .then_wait_until_tick(0, move |helper| {
                helper.assert_block_present(&id("stone"), pos)
            })
            .then_wait_at_least(1, |helper| {
                helper.assert_true(helper.tick() >= 3, Component::literal("waiting"))
            })
            .then_succeed();
        Ok(())
    });
    let functions = TestFunctionRegistry::from([(id("sample:body"), function)]);
    test.position = Some(GlobalPos {
        dimension: id("overworld"),
        pos: [0, 0, 0],
    });
    let mut runner = GameTestRunner::from_info(vec![test]).unwrap();
    let mut reporter = RecordingReporter::default();
    runner.start(&mut world, &environments).unwrap();
    execute_ticks(
        &mut runner,
        &mut world,
        &functions,
        &environments,
        &mut reporter,
    );
    assert_eq!(reporter.passed, 1);
    assert_eq!(runner.tracker.tests()[0].tick, 3);
}

#[test]
fn sequence_assertion_records_timeout_then_runs_on_the_completion_tick() {
    let mut world = world();
    let mut environment = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environment);
    let mut test_data = data(true);
    test_data.max_ticks = 2;
    let mut runner = GameTestRunner::from_info(vec![info(test_data)])
        .unwrap()
        .with_grid(StructureGridSpawner::new(|_| [4, 0, 0], 8, false), false);
    let body: TestFunction = Arc::new(|helper| {
        helper.succeed_when(|helper| helper.fail(Component::literal("not ready")))
    });
    let functions = TestFunctionRegistry::from([(id("sample:body"), body)]);
    runner.start(&mut world, &environment).unwrap();
    let mut reporter = RecordingReporter::default();
    let mut ticker = GameTestTicker::default();
    for _ in -1..=3 {
        ticker
            .tick(
                &mut runner,
                &mut world,
                &functions,
                &environment,
                &mut reporter,
            )
            .unwrap();
    }
    let pending = &runner.tracker.tests()[0];
    assert!(!pending.done);
    assert_eq!(
        pending.error.as_ref().unwrap().to_string(),
        "not ready on tick 3"
    );
    assert_eq!(reporter.failed, 0);
    ticker
        .tick(
            &mut runner,
            &mut world,
            &functions,
            &environment,
            &mut reporter,
        )
        .unwrap();
    assert_eq!(reporter.failed, 1);
    let result = &runner.tracker.tests()[0];
    let GameTestException::Assert(error) = result.error.as_ref().unwrap() else {
        panic!("expected the waiting assertion");
    };
    assert_eq!(error.tick, 4);
    assert_eq!(
        result.error.as_ref().unwrap().to_string(),
        "not ready on tick 4"
    );
}

#[test]
fn sequence_delay_mismatch_overrides_success_and_timeout_can_override_a_late_success() {
    for (end, expected) in [
        (0, "Succeeded in invalid tick: expected 1 on tick 0"),
        (2, "No sequences finished within 1 ticks"),
    ] {
        let mut world = world();
        let mut environments = EnvironmentRegistry::new();
        GameTestEnvironments::bootstrap(&mut environments);
        let mut test_data = data(true);
        test_data.max_ticks = 1;
        let mut runner = GameTestRunner::from_info(vec![info(test_data)])
            .unwrap()
            .with_grid(StructureGridSpawner::new(|_| [0; 3], 8, false), false);
        let body: TestFunction = Arc::new(move |helper| {
            let sequence = helper.start_sequence();
            if end == 0 {
                sequence.then_wait_until_tick(1, |helper| {
                    helper.succeed();
                    Ok(())
                });
            } else {
                sequence.then_idle(end).then_succeed();
            }
            Ok(())
        });
        let functions = TestFunctionRegistry::from([(id("sample:body"), body)]);
        runner.start(&mut world, &environments).unwrap();
        execute_ticks(
            &mut runner,
            &mut world,
            &functions,
            &environments,
            &mut RecordingReporter::default(),
        );
        assert_eq!(
            runner.tracker.tests()[0]
                .error
                .as_ref()
                .unwrap()
                .to_string(),
            expected
        );
    }
}

#[test]
fn runner_waits_for_chunks_and_setup_ticks() {
    let mut world = world();
    let dim = id("overworld");
    world.levels.get_mut(&dim).unwrap().pause_chunks = true;
    let mut body = data(true);
    body.setup_ticks = 2;
    let mut runner = GameTestRunner::from_info(vec![info(body)])
        .unwrap()
        .with_grid(StructureGridSpawner::new(|_| [0; 3], 8, false), false);
    let function: TestFunction = Arc::new(|helper| {
        helper.succeed();
        Ok(())
    });
    let functions = TestFunctionRegistry::from([(id("sample:body"), function)]);
    let mut environments = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environments);
    runner.start(&mut world, &environments).unwrap();
    let mut ticker = GameTestTicker::default();
    let mut reporter = RecordingReporter::default();
    for _ in 0..5 {
        ticker
            .tick(
                &mut runner,
                &mut world,
                &functions,
                &environments,
                &mut reporter,
            )
            .unwrap();
    }
    assert_eq!(runner.tracker.tests()[0].tick, -4);
    world.levels.get_mut(&dim).unwrap().pause_chunks = false;
    for tick in -3..=0 {
        ticker
            .tick(
                &mut runner,
                &mut world,
                &functions,
                &environments,
                &mut reporter,
            )
            .unwrap();
        assert_eq!(runner.tracker.tests()[0].tick, tick);
    }
    assert_eq!(reporter.passed, 1);
}

#[test]
fn block_based_tests_trigger_start_and_prefer_accept_to_fail() {
    let mut world = world();
    let mut data = data(true);
    data.max_ticks = 1;
    let template = world.templates.get_mut(&data.structure).unwrap();
    for (i, mode) in [
        TestBlockMode::Start,
        TestBlockMode::Accept,
        TestBlockMode::Fail,
    ]
    .into_iter()
    .enumerate()
    {
        let mut block = GameTestBlock::new(id("test_block"));
        block.test_signal = Some(TestBlockSignal {
            mode,
            triggered: i != 0,
            message: "failure".into(),
        });
        template.blocks.insert([i as i32, 0, 0], block);
    }
    let test = Arc::new(GameTestInstance::BlockBased(BlockBasedTestInstance {
        data,
    }));
    let mut runner =
        GameTestRunner::from_info(vec![GameTestBatchFactory::direct(id("sample:block"), test)])
            .unwrap()
            .with_grid(StructureGridSpawner::new(|_| [0; 3], 8, false), false);
    let mut environments = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environments);
    runner.start(&mut world, &environments).unwrap();
    let mut reporter = RecordingReporter::default();
    execute_ticks(
        &mut runner,
        &mut world,
        &TestFunctionRegistry::new(),
        &environments,
        &mut reporter,
    );
    assert_eq!(reporter.passed, 1);
    assert_eq!(world.block(&id("overworld"), [0, 1, 1]).redstone, 15);
}

#[test]
fn batches_group_by_environment_and_dimension_with_partition_indices() {
    let mut tests: Vec<_> = (0..51).map(|_| info(data(true))).collect();
    let mut nether = data(false);
    nether.dimension = id("the_nether");
    tests.push(info(nether));
    let mut weather = data(false);
    weather.environment = EnvironmentHolder::Direct(Arc::new(TestEnvironmentDefinition::Weather {
        weather: Weather::Rain,
    }));
    let test = function(weather.clone());
    tests.push(GameTestBatchFactory::direct(
        id("sample:shared_1"),
        test.clone(),
    ));
    tests.push(GameTestBatchFactory::direct(id("sample:shared_2"), test));
    weather.environment = EnvironmentHolder::Direct(Arc::new(TestEnvironmentDefinition::Weather {
        weather: Weather::Rain,
    }));
    tests.push(info(weather));
    let batches = GameTestBatchFactory::from_game_test_info(tests, 50).unwrap();
    assert_eq!(
        batches
            .iter()
            .map(|batch| (batch.index, batch.tests.len()))
            .collect::<Vec<_>>(),
        [(0, 50), (1, 1), (0, 1), (0, 2), (0, 1)]
    );
    assert_eq!(batches[2].dimension, id("the_nether"));
}

#[test]
fn grid_layout_includes_padding_and_rotated_width_and_restarts_per_dimension() {
    let mut world = world();
    let mut grid = StructureGridSpawner::new(
        |dim| {
            if dim.as_str() == "minecraft:overworld" {
                [10, 4, 20]
            } else {
                [4, 0, 0]
            }
        },
        2,
        true,
    );
    let mut first_data = data(true);
    first_data.padding = 1;
    let mut first = info(first_data);
    assert!(grid.spawn_structure(&mut first, &mut world).unwrap());
    assert_eq!(first.position.unwrap().pos, [10, 4, 20]);
    let mut second = info(data(true));
    second.extra_rotation = Rotation::Clockwise90;
    assert!(grid.spawn_structure(&mut second, &mut world).unwrap());
    assert_eq!(second.position.as_ref().unwrap().pos, [20, 4, 20]);
    assert_eq!(second.structure().unwrap().origin(), [23, 5, 21]);
    assert_eq!(grid.next_corner(&id("overworld")), [10, 4, 33]);
    assert_eq!(grid.next_corner(&id("the_nether")), [4, 0, 0]);
    grid.on_batch_start(&mut world);
    assert_eq!(grid.next_corner(&id("overworld")), [10, 4, 20]);
}

#[derive(Clone)]
struct BatchEvents(Rc<RefCell<Vec<(bool, usize, usize)>>>);
impl GameTestBatchListener for BatchEvents {
    fn test_batch_starting(&mut self, batch: &GameTestBatch) {
        self.0
            .borrow_mut()
            .push((true, batch.index, batch.tests.len()));
    }
    fn test_batch_finished(&mut self, batch: &GameTestBatch) {
        self.0
            .borrow_mut()
            .push((false, batch.index, batch.tests.len()));
    }
}

#[test]
fn runner_batches_flaky_retries_and_tracks_each_attempt() {
    let mut world = world();
    let mut environment = EnvironmentRegistry::new();
    GameTestEnvironments::bootstrap(&mut environment);
    let mut flaky = data(false);
    flaky.max_attempts = 3;
    flaky.required_successes = 2;
    let mut runner = GameTestRunner::from_info(vec![info(flaky)])
        .unwrap()
        .with_grid(StructureGridSpawner::new(|_| [0; 3], 8, false), false);
    let events = Rc::new(RefCell::new(Vec::new()));
    runner.add_batch_listener(BatchEvents(events.clone()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let body: TestFunction = Arc::new(move |helper| {
        if counter.fetch_add(1, Ordering::Relaxed) == 0 {
            return helper.fail(Component::literal("flaky"));
        }
        helper.succeed();
        Ok(())
    });
    let functions = TestFunctionRegistry::from([(id("sample:body"), body)]);
    runner.start(&mut world, &environment).unwrap();
    let mut reporter = RecordingReporter::default();
    execute_ticks(
        &mut runner,
        &mut world,
        &functions,
        &environment,
        &mut reporter,
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 3);
    assert_eq!((reporter.passed, reporter.failed), (1, 0));
    assert_eq!(runner.tracker.progress_bar(), "[x++]");
    assert_eq!(runner.tracker.failed_optional_count(), 1);
    assert_eq!(runner.tracker.failed_required_count(), 0);
    assert_eq!(
        runner
            .failed_tests
            .last_failed_tests()
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        [&id("sample:case")]
    );
    assert_eq!(*events.borrow(), [(true, 0, 1), (false, 0, 1)].repeat(3));
    assert!(world.levels[&id("overworld")].forced_chunks.is_empty());
}

#[test]
fn retry_options_account_for_halt_on_failure_and_unlimited_attempts() {
    let retries = RetryOptions {
        number_of_tries: 3,
        halt_on_failure: true,
    };
    assert!(retries.has_tries_left(2, 2));
    assert!(!retries.has_tries_left(2, 1));
    assert!(!retries.has_tries_left(3, 3));
    let unlimited = RetryOptions {
        number_of_tries: 0,
        halt_on_failure: false,
    };
    assert!(unlimited.has_tries_left(1000, 0));
    assert!(unlimited.unlimited_tries());
    assert!(!RetryOptions::NO_RETRIES.has_retries());
}

#[test]
fn failed_and_multiple_trackers_track_required_and_optional_separately() {
    let mut required = info(data(true)).snapshot();
    let mut optional = info(data(false)).snapshot();
    for test in [&mut required, &mut optional] {
        test.started = true;
        test.done = true;
        test.error = Some(GameTestException::unknown("failed"));
    }
    let idle = info(data(true)).snapshot();
    let mut tracker = MultipleTestTracker::new(vec![required.clone(), idle, optional]);
    assert_eq!(tracker.progress_bar(), "[X x]");
    assert_eq!(tracker.done_count(), 2);
    assert_eq!(tracker.failed_optional_count(), 1);
    assert_eq!(tracker.failed_required().next().unwrap().id, required.id);
    assert!(!tracker.is_done());
    tracker.remove(1);
    assert!(tracker.is_done());

    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    tracker.add_failure_listener(move |test| recorded.borrow_mut().push(test.id.clone()));
    let index = tracker.add_test_to_track(info(data(true)).snapshot());
    tracker.update(index, required.clone());
    tracker.update(index, required.clone());
    assert_eq!(*events.borrow(), [required.id.clone()]);

    let mut failed = FailedTestTracker::default();
    failed.remember_failed_test(required.id.clone(), required.test.clone());
    failed.remember_failed_test(required.id.clone(), required.test.clone());
    assert_eq!(failed.last_failed_tests().count(), 1);
    failed.forget_failed_tests();
    assert_eq!(failed.last_failed_tests().count(), 0);
}

#[test]
fn junit_like_reporter_matches_java_dom_serializer_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let dest = temp.path().join("results.xml");
    let mut reporter = JUnitLikeTestReporter::with_timestamp(&dest, "2026-12-14T12:00:00Z");
    let mut result = info(data(true)).snapshot();
    result.position = Some(GlobalPos {
        dimension: id("overworld"),
        pos: [1, 2, 3],
    });
    result.error = Some(GameTestException::unknown("'\"<>&\t\n\r😂©\u{85}\u{2028}"));
    reporter.on_test_failed(&result);
    let mut optional = info(data(false)).snapshot();
    optional.position.clone_from(&result.position);
    optional.error = Some(GameTestException::unknown("ignored"));
    optional.run_time_ms = 1;
    reporter.on_test_failed(&optional);
    result.error = None;
    result.run_time_ms = 250;
    reporter.on_test_success(&result);
    assert_eq!(
        reporter.xml(Some(1200)).unwrap(),
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><testsuite>",
            "<testsuite time=\"1.2\" timestamp=\"2026-12-14T12:00:00Z\">",
            "<testcase classname=\"sample:test_template\" name=\"sample:case\" time=\"0.0\">",
            "<failure message=\"(1, 2, 3) '&quot;&lt;&gt;&amp;&#9;&#10;&#13;&#128514;©\u{85}\u{2028}\"/></testcase>",
            "<testcase classname=\"sample:test_template\" name=\"sample:case\" time=\"0.001\">",
            "<skipped message=\"(1, 2, 3) ignored\"/></testcase>",
            "<testcase classname=\"sample:test_template\" name=\"sample:case\" time=\"0.25\"/>",
            "</testsuite></testsuite>"
        )
    );
    reporter.finish().unwrap();
    assert!(
        std::fs::read_to_string(&dest)
            .unwrap()
            .ends_with("</testsuite></testsuite>")
    );
    let mut invalid = JUnitLikeTestReporter::new(dest);
    result.error = Some(GameTestException::unknown("\u{1}"));
    invalid.on_test_failed(&result);
    assert!(invalid.xml(None).is_err());
}

#[test]
fn test_command_parses_exact_canvas_subcommands_and_argument_branches() {
    assert_eq!(
        TestCommand::parse("/test run sample:* 3 true 2 10", false).unwrap(),
        TestCommand::Run {
            selection: RunSelection::Registered("sample:*".parse().unwrap()),
            retries: RetryOptions {
                number_of_tries: 3,
                halt_on_failure: true
            },
            rotation_steps: 2,
            tests_per_row: 10
        }
    );
    assert_eq!(
        TestCommand::parse("test runfailed true 0 false 1 9", false).unwrap(),
        TestCommand::Run {
            selection: RunSelection::Failed {
                only_required: true
            },
            retries: RetryOptions {
                number_of_tries: 0,
                halt_on_failure: false
            },
            rotation_steps: 1,
            tests_per_row: 9
        }
    );
    assert_eq!(
        TestCommand::parse("test create sample:id 2", false).unwrap(),
        TestCommand::Create {
            id: id("sample:id"),
            size: [2; 3]
        }
    );
    assert_eq!(
        TestCommand::parse("test clearall 5000", false).unwrap(),
        TestCommand::Clear(PositionSelection::Around(1024))
    );
    for command in [
        "runthese",
        "runclosest",
        "runthat",
        "resetclosest",
        "resetthat",
        "resetthese",
        "clearthat",
        "clearthese",
        "clearall",
        "stop",
        "pos",
        "runfailed",
        "runfailed false",
    ] {
        assert!(
            TestCommand::parse(&format!("test {command}"), false).is_ok(),
            "{command}"
        );
    }
    for command in [
        "runall",
        "run",
        "run a -1",
        "runthese 1 false 0",
        "run a 1 2",
        "create a 1 2",
        "verify",
        "locate",
        "export a",
        "exportclosest",
        "pos a/b",
    ] {
        assert!(
            TestCommand::parse(&format!("test {command}"), false).is_err(),
            "{command}"
        );
    }
    assert!(TestCommand::parse("test export a", true).is_ok());
    assert!(TestCommand::parse("test exportthat", true).is_ok());
}

#[test]
fn test_command_dispatch_creates_runs_locates_and_clears_structures() {
    let mut world = world();
    let mut runtime = TestCommandRuntime::default();
    let mut source = TestCommandSource {
        dimension: id("overworld"),
        position: Vec3::new(0.0, 4.0, 0.0),
        permission_level: 1,
        camera: None,
    };
    assert_eq!(
        runtime
            .execute("test create always_pass", &source, &mut world)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    source.permission_level = 2;
    assert_eq!(
        runtime
            .execute("/test create always_pass 2 3 4", &source, &mut world)
            .unwrap(),
        1
    );
    assert_eq!(world.block(&source.dimension, [1, 1, 7]).id, id("bedrock"));
    assert_eq!(
        runtime
            .execute("/test locate always_*", &source, &mut world)
            .unwrap(),
        1
    );
    assert_eq!(
        runtime
            .execute("/test runclosest", &source, &mut world)
            .unwrap(),
        1
    );
    for _ in 0..10 {
        runtime.tick(&mut world).unwrap();
    }
    let runner = runtime.runner.as_ref().unwrap();
    assert!(runner.is_stopped());
    assert_eq!(runner.tracker.progress_bar(), "[+]");
    assert_eq!(
        runtime
            .execute("/test resetclosest", &source, &mut world)
            .unwrap(),
        1
    );
    assert_eq!(
        runtime
            .execute("/test clearall", &source, &mut world)
            .unwrap(),
        1
    );
    assert!(world.find_structures(&source.dimension).is_empty());
    assert_eq!(
        runtime
            .execute("/test runmultiple always_pass 2", &source, &mut world)
            .unwrap(),
        1
    );
    assert_eq!(runtime.runner.as_ref().unwrap().initial_count(), 2);
    assert_eq!(
        runtime.execute("/test stop", &source, &mut world).unwrap(),
        1
    );
    assert!(runtime.runner.is_none());
}

#[test]
fn standalone_server_uses_selection_repeat_and_exit_accounting() {
    let mut world = world();
    let mut runtime = TestCommandRuntime::default();
    let options = GameTestMainUtil::parse(["--tests", "*", "--repeatCount=2"]).unwrap();
    let mut server = GameTestServer::create(
        &options,
        &runtime.instances,
        &mut world,
        &runtime.environments,
        |_, _| 0,
    )
    .unwrap();
    assert_eq!(server.runner.initial_count(), 2);
    let mut exit = None;
    for _ in 0..10 {
        exit = server
            .tick(&mut world, &runtime.functions, &runtime.environments)
            .unwrap();
        if exit.is_some() {
            break;
        }
    }
    assert_eq!(exit, Some(0));
    assert!(GameTestMainUtil::parse(["--verify", "true"]).is_err());
    assert!(GameTestServer::native_region_threaded_server().is_err());
    let mut manual = data(false);
    manual.manual_only = true;
    runtime
        .instances
        .insert(id("sample:manual"), function(manual));
    let options = GameTestMainUtil::parse(["--tests", "sample:*"]).unwrap();
    assert!(GameTestServer::evaluate_tests_to_run(&options, &runtime.instances, &world).is_err());
}
