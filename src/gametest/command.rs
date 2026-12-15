use std::{collections::BTreeSet, io};

use crate::{
    chat::{ClickEvent, Component, HoverEvent, Style, TextColor, TranslationArg},
    command_args::Reader,
    phys::{BlockPos, Direction},
};

use super::{
    EnvironmentRegistry, FailedTestTracker, GameTestBatch, GameTestBatchListener, GameTestBlock,
    GameTestInfo, GameTestRunner, GameTestTicker, GameTestWorld, GlobalPos, PositionSelection,
    RetryOptions, Rotation, StructureGridSpawner, StructureUtils, TestCommandSource, TestFinder,
    TestFunctionRegistry, TestId, TestInstanceFinder, TestInstanceRegistry, TestPosFinder,
    TestSelector, TestStatus,
    data::invalid,
    helper::floor_pos,
    messages::translated,
    structure::{offset, subtract},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunSelection {
    Registered(TestSelector),
    Placed(PositionSelection),
    Failed { only_required: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestCommand {
    Run {
        selection: RunSelection,
        retries: RetryOptions,
        rotation_steps: i32,
        tests_per_row: i32,
    },
    RunMultiple {
        selector: TestSelector,
        amount: i32,
    },
    Verify(TestSelector),
    Locate(TestSelector),
    Reset(PositionSelection),
    Clear(PositionSelection),
    Stop,
    Pos {
        variable: String,
    },
    Create {
        id: TestId,
        size: BlockPos,
    },
    Export(TestId),
    ExportPlaced(PositionSelection),
}

pub struct TestCommandRuntime {
    pub instances: TestInstanceRegistry,
    pub environments: EnvironmentRegistry,
    pub functions: TestFunctionRegistry,
    pub reporter: super::GlobalTestReporter,
    pub runner: Option<GameTestRunner>,
    pub failed: FailedTestTracker,
    pub ide_exports: bool,
    ticker: GameTestTicker,
    completed_summary: bool,
    source: Option<TestCommandSource>,
    batch_messages: Option<BatchMessages>,
}

impl Default for TestCommandRuntime {
    fn default() -> Self {
        let mut runtime = Self {
            instances: TestInstanceRegistry::new(),
            environments: EnvironmentRegistry::new(),
            functions: TestFunctionRegistry::new(),
            reporter: super::GlobalTestReporter::default(),
            runner: None,
            failed: FailedTestTracker::default(),
            ide_exports: false,
            ticker: GameTestTicker::default(),
            completed_summary: false,
            source: None,
            batch_messages: None,
        };
        super::GameTestInstances::bootstrap(&mut runtime.instances);
        super::GameTestEnvironments::bootstrap(&mut runtime.environments);
        super::BuiltinTestFunctions::bootstrap(&mut runtime.functions, &[]);
        runtime
    }
}

impl TestCommand {
    pub const TEST_NEARBY_SEARCH_RADIUS: i32 = 15;
    pub const TEST_FULL_SEARCH_RADIUS: i32 = 250;
    pub const VERIFY_TEST_GRID_AXIS_SIZE: i32 = 10;
    pub const VERIFY_TEST_BATCH_SIZE: usize = 100;

    pub fn parse(input: &str, ide_exports: bool) -> io::Result<Self> {
        let mut tokens = input.split_whitespace();
        if !matches!(tokens.next(), Some("test" | "/test")) {
            return Err(invalid("Expected /test"));
        }
        let subcommand = tokens
            .next()
            .ok_or_else(|| invalid("Expected a test subcommand"))?;
        let mut args: Vec<_> = tokens.collect();
        let exact = |command| {
            if args.is_empty() {
                Ok(command)
            } else {
                Err(invalid("Unexpected argument"))
            }
        };
        let selected = |selection, args: &[&str], configurable| {
            let (retries, rotation_steps, tests_per_row) = run_options(args, configurable)?;
            Ok(Self::Run {
                selection,
                retries,
                rotation_steps,
                tests_per_row,
            })
        };
        match subcommand {
            "run" => {
                let (selector, options) = args
                    .split_first()
                    .ok_or_else(|| invalid("Expected a test selector"))?;
                selected(
                    RunSelection::Registered(parse_selector(selector)?),
                    options,
                    true,
                )
            }
            "runmultiple" => {
                let (selector, amount) = match args.as_slice() {
                    [selector] => (*selector, 1),
                    [selector, amount] => (*selector, parse_int(amount)?),
                    _ => return Err(invalid("Expected a selector and optional amount")),
                };
                Ok(Self::RunMultiple {
                    selector: parse_selector(selector)?,
                    amount,
                })
            }
            "runthese" | "runclosest" | "runthat" => selected(
                RunSelection::Placed(position_selection(subcommand)),
                &args,
                false,
            ),
            "runfailed" => {
                let required = args.first().and_then(|arg| parse_bool(arg).ok());
                if required.is_some() {
                    args.remove(0);
                }
                let only_required = required.unwrap_or(false);
                selected(RunSelection::Failed { only_required }, &args, true)
            }
            "verify" | "locate" => {
                let [selector] = args.as_slice() else {
                    return Err(invalid("Expected one test selector"));
                };
                let selector = parse_selector(selector)?;
                Ok(if subcommand == "verify" {
                    Self::Verify(selector)
                } else {
                    Self::Locate(selector)
                })
            }
            "resetclosest" | "resetthese" | "resetthat" => {
                exact(Self::Reset(position_selection(subcommand)))
            }
            "clearthat" | "clearthese" => exact(Self::Clear(position_selection(subcommand))),
            "clearall" => {
                let radius = match args.as_slice() {
                    [] => 250,
                    [radius] => parse_int(radius)?.clamp(0, 1024),
                    _ => return Err(invalid("Expected an optional radius")),
                };
                Ok(Self::Clear(PositionSelection::Around(radius)))
            }
            "stop" => exact(Self::Stop),
            "pos" => {
                let variable = match args.as_slice() {
                    [] => "pos",
                    [variable] if Reader::new(variable).read_unquoted() == *variable => variable,
                    _ => return Err(invalid("Expected an unquoted variable name")),
                };
                Ok(Self::Pos {
                    variable: variable.into(),
                })
            }
            "create" => {
                let (id, dimensions) = args
                    .split_first()
                    .ok_or_else(|| invalid("Expected a test ID"))?;
                let size = match dimensions {
                    [] => [5; 3],
                    [width] => [parse_int(width)?; 3],
                    [width, height, depth] => {
                        [parse_int(width)?, parse_int(height)?, parse_int(depth)?]
                    }
                    _ => return Err(invalid("Expected width or width, height and depth")),
                };
                Ok(Self::Create {
                    id: id.parse()?,
                    size,
                })
            }
            "export" if ide_exports => {
                let [id] = args.as_slice() else {
                    return Err(invalid("Expected one test ID"));
                };
                Ok(Self::Export(id.parse()?))
            }
            "exportclosest" | "exportthese" | "exportthat" if ide_exports => {
                exact(Self::ExportPlaced(position_selection(subcommand)))
            }
            _ => Err(invalid(format!("Unknown test subcommand {subcommand}"))),
        }
    }

    pub fn suggest_test_instance_ids(tests: &TestInstanceRegistry, remaining: &str) -> Vec<String> {
        suggestions(tests.keys(), remaining, true)
    }

    pub fn suggest_test_functions(tests: &TestFunctionRegistry, remaining: &str) -> Vec<String> {
        suggestions(tests.keys(), remaining, false)
    }
}

fn suggestions<'a>(
    ids: impl Iterator<Item = &'a TestId>,
    remaining: &str,
    shorten: bool,
) -> Vec<String> {
    let remaining = remaining.to_ascii_lowercase();
    ids.filter_map(|id| {
        let (namespace, path) = id.as_str().split_once(':').unwrap();
        let word = |s: &str| {
            s.starts_with(&remaining)
                || s.match_indices('_')
                    .any(|(i, _)| s[i + 1..].starts_with(&remaining))
        };
        let matches = if remaining.contains(':') {
            word(id.as_str())
        } else {
            word(namespace) || word(path)
        };
        matches.then(|| {
            if shorten && namespace == "minecraft" {
                path.into()
            } else {
                id.to_string()
            }
        })
    })
    .collect()
}

fn parse_selector(value: &str) -> io::Result<TestSelector> {
    value.parse().map_err(invalid)
}
fn parse_int(arg: &str) -> io::Result<i32> {
    let mut reader = Reader::new(arg);
    let value = reader.read_int().map_err(invalid)?;
    if !reader.remaining().is_empty() {
        return Err(invalid("Invalid integer"));
    }
    Ok(value)
}

fn parse_bool(arg: &str) -> io::Result<bool> {
    let mut reader = Reader::new(arg);
    let value = reader.read_bool().map_err(invalid)?;
    if !reader.remaining().is_empty() {
        return Err(invalid("Invalid boolean"));
    }
    Ok(value)
}

fn run_options(args: &[&str], configurable: bool) -> io::Result<(RetryOptions, i32, i32)> {
    let [attempts, rest @ ..] = args else {
        return Ok((RetryOptions::NO_RETRIES, 0, 8));
    };
    if args.len() > if configurable { 4 } else { 2 } {
        return Err(invalid("Unexpected run argument"));
    }
    let number_of_tries = parse_int(attempts)?;
    if number_of_tries < 0 {
        return Err(invalid("Number of tries must be at least zero"));
    }
    let halt_on_failure = rest
        .first()
        .map(|value| parse_bool(value))
        .transpose()?
        .unwrap_or(false);
    let rotation = rest
        .get(1)
        .map(|arg| parse_int(arg))
        .transpose()?
        .unwrap_or(0);
    let rows = rest
        .get(2)
        .map(|arg| parse_int(arg))
        .transpose()?
        .unwrap_or(8);
    Ok((
        RetryOptions {
            number_of_tries,
            halt_on_failure,
        },
        rotation,
        rows,
    ))
}

fn position_selection(command: &str) -> PositionSelection {
    if command.ends_with("closest") {
        PositionSelection::Nearest
    } else if command.ends_with("that") {
        PositionSelection::LookedAt
    } else {
        PositionSelection::Around(TestCommand::TEST_FULL_SEARCH_RADIUS)
    }
}

impl TestCommandRuntime {
    pub fn execute(
        &mut self,
        input: &str,
        source: &TestCommandSource,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<i32> {
        let command = TestCommand::parse(input, self.ide_exports)?;
        self.dispatch(command, source, world)
    }

    pub fn dispatch(
        &mut self,
        command: TestCommand,
        source: &TestCommandSource,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<i32> {
        if source.permission_level < 2 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "/test requires gamemaster permission",
            ));
        }
        if !self.ide_exports
            && matches!(
                command,
                TestCommand::Export(_) | TestCommand::ExportPlaced(_)
            )
        {
            return Err(invalid("Unknown test subcommand"));
        }
        match command {
            TestCommand::Stop => {
                self.stop(world);
                Ok(1)
            }
            TestCommand::Run {
                selection,
                retries,
                rotation_steps,
                tests_per_row,
            } => {
                let finder = match &selection {
                    RunSelection::Registered(selector) => self.find_registered(source, selector)?,
                    RunSelection::Placed(selection) => TestFinder::by_position(source, *selection),
                    RunSelection::Failed { only_required } => {
                        self.stop(world);
                        TestFinder::failed_tests(source, *only_required, &self.failed)
                    }
                };
                self.stop(world);
                let tests = self.infos(&finder, retries, rotation_steps, world)?;
                self.run(tests, tests_per_row, source, world)
            }
            TestCommand::RunMultiple { selector, amount } => {
                let finder = self
                    .find_registered(source, &selector)?
                    .create_multiple_copies(amount);
                self.stop(world);
                let tests = self.infos(&finder, RetryOptions::NO_RETRIES, 0, world)?;
                self.run(tests, 8, source, world)
            }
            TestCommand::Verify(selector) => {
                let finder = self.find_registered(source, &selector)?;
                self.stop(world);
                let tests = self.infos(&finder, RetryOptions::NO_RETRIES, 0, world)?;
                self.failed.forget_failed_tests();
                let mut batches = Vec::new();
                for test in tests {
                    for rotation in Rotation::ALL {
                        let copies = (0..TestCommand::VERIFY_TEST_BATCH_SIZE)
                            .map(|_| {
                                let mut copy = test.copy_reset();
                                copy.extra_rotation = rotation;
                                copy
                            })
                            .collect();
                        batches.push(GameTestBatch::new(
                            rotation as usize,
                            copies,
                            test.test.data().environment.clone(),
                            test.dimension().clone(),
                        )?);
                    }
                }
                let grid = grid(source, world, TestCommand::VERIFY_TEST_GRID_AXIS_SIZE, true);
                self.start(
                    GameTestRunner::from_batches(batches)
                        .with_grid(grid, true)
                        .with_tests_per_batch(TestCommand::VERIFY_TEST_BATCH_SIZE)
                        .halt_on_error()
                        .clear_between_batches(),
                    source,
                    world,
                )
            }
            TestCommand::Clear(selection) => {
                self.stop(world);
                let positions = TestFinder::by_position(source, selection).find_test_pos(world);
                let mut count = 0;
                for position in positions {
                    if let Some(structure) = world.test_structure(&position) {
                        StructureUtils::clear_space_for_structure(world, &structure);
                        world.remove_barriers(&structure);
                        world.destroy_test_structure(&position);
                        count += 1;
                    }
                }
                if count == 0 {
                    return Err(command_error("commands.test.clear.error.no_tests", vec![]));
                }
                world.send_message(translated(
                    "commands.test.clear.success",
                    vec![i64::from(count).into()],
                ));
                Ok(count)
            }
            TestCommand::Reset(selection) => {
                self.stop(world);
                let finder = TestFinder::by_position(source, selection);
                let tests = self.infos(&finder, RetryOptions::NO_RETRIES, 0, world)?;
                let count = tests.len() as i32;
                for test in tests {
                    let Some(position) = test.position else {
                        continue;
                    };
                    if let Some(structure) = world.test_structure(&position) {
                        world.remove_barriers(&structure);
                        world.reset_test_markers(&position);
                        if world.place_template(&structure, &test.test.data().structure) {
                            let message = translated(
                                "test_instance_block.reset_success",
                                vec![structure.test.to_string().into()],
                            );
                            world.send_message(
                                message.with_color(TextColor::named("green").unwrap()),
                            );
                        }
                        world.set_test_status(&position, TestStatus::Cleared);
                    }
                }
                if count == 0 {
                    return Err(command_error("commands.test.clear.error.no_tests", vec![]));
                }
                world.send_message(translated(
                    "commands.test.reset.success",
                    vec![i64::from(count).into()],
                ));
                Ok(count)
            }
            TestCommand::Create { id, size } => {
                if size.iter().any(|&n| n > 48) {
                    return Err(command_error(
                        "commands.test.error.too_large",
                        vec![48_i64.into()],
                    ));
                }
                let anchor = GlobalPos {
                    pos: test_position(source, world, &source.dimension),
                    dimension: source.dimension.clone(),
                };
                let structure =
                    StructureUtils::create_new_empty_test(world, anchor, id, size, Rotation::None)?;
                let low = structure.north_west();
                let high = offset(low, [size[0].wrapping_sub(1), 0, size[2].wrapping_sub(1)]);
                for pos in StructureUtils::blocks_between(low, high) {
                    world.set_block(&source.dimension, pos, GameTestBlock::vanilla("bedrock"));
                }
                world.send_message(translated(
                    "commands.test.create.success",
                    vec![structure.test.to_string().into()],
                ));
                Ok(1)
            }
            TestCommand::Locate(selector) => {
                let finder = self.find_registered(source, &selector)?;
                locate(&finder, world)
            }
            TestCommand::Pos { variable } => show_pos(source, world, &variable),
            TestCommand::Export(id) => {
                let test = self.instances.get(&id).ok_or_else(|| {
                    command_error("commands.test.error.test_instance_not_found", vec![])
                })?;
                // Canvas's template export API returns true on error.
                match world.export_template(&source.dimension, &test.data().structure) {
                    Ok(()) => Ok(1),
                    Err(error) => {
                        world.send_message(Component::literal(error.to_string()));
                        Ok(0)
                    }
                }
            }
            TestCommand::ExportPlaced(selection) => {
                let positions = TestFinder::by_position(source, selection).find_test_pos(world);
                if positions.is_empty() {
                    return Err(invalid("Could not find any structures to export"));
                }
                let count = positions.len();
                let mut all_good = true;
                for position in positions {
                    let structure = world.test_structure(&position).ok_or_else(|| {
                        command_error("commands.test.error.test_instance_not_found", vec![])
                    })?;
                    let template = self
                        .instances
                        .get(&structure.test)
                        .map_or(&structure.test, |test| &test.data().structure);
                    world.save_test_template(&structure, template)?;
                    match world.export_template(&position.dimension, template) {
                        Ok(()) => all_good = false,
                        Err(error) => world.send_message(Component::literal(error.to_string())),
                    }
                }
                world.send_message(Component::literal(format!("Exported {count} structures")));
                Ok(i32::from(!all_good))
            }
        }
    }

    fn find_registered<'a>(
        &self,
        source: &'a TestCommandSource,
        selector: &TestSelector,
    ) -> io::Result<TestFinder<'a>> {
        let finder = TestFinder::by_resource_selection(source, selector, &self.instances);
        if finder.find_tests().is_empty() {
            return Err(command_error(
                "argument.resource_selector.not_found",
                vec![
                    selector.to_string().into(),
                    "minecraft:test_instance".to_owned().into(),
                ],
            ));
        }
        Ok(finder)
    }

    fn infos(
        &self,
        finder: &TestFinder<'_>,
        retries: RetryOptions,
        steps: i32,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<Vec<GameTestInfo>> {
        let source = finder.source;
        let positions = finder.find_test_pos(world);
        let mut tests = Vec::new();
        for position in positions {
            let Some(structure) = world.test_structure(&position) else {
                world.send_message(translated(
                    "commands.test.error.test_instance_not_found.position",
                    coords(position.pos),
                ));
                continue;
            };
            let Some(test) = self.instances.get(&structure.test) else {
                world.send_message(translated(
                    "commands.test.error.non_existant_test",
                    vec![structure.test.to_string().into()],
                ));
                continue;
            };
            if !template_exists(world, source, &test.data().structure) {
                continue;
            }
            let mut info =
                GameTestInfo::new(structure.test, test.clone(), structure.rotation, retries);
            info.position = Some(position);
            tests.push(info);
        }
        let dimensions = world.dimensions();
        for (id, test) in finder.find_tests() {
            if !template_exists(world, source, &test.data().structure) {
                continue;
            }
            if !dimensions.contains(&test.data().dimension) {
                world.send_message(Component::literal(format!(
                    "Could not resolve level for dimension: {}",
                    test.data().dimension
                )));
                continue;
            }
            tests.push(GameTestInfo::new(
                id.clone(),
                test.clone(),
                StructureUtils::rotation_for_steps(steps)?,
                retries,
            ));
        }
        Ok(tests)
    }

    fn run(
        &mut self,
        tests: Vec<GameTestInfo>,
        rows: i32,
        source: &TestCommandSource,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<i32> {
        if tests.is_empty() {
            world.send_message(translated("commands.test.no_tests", vec![]));
            return Ok(0);
        }
        self.failed.forget_failed_tests();
        world.send_message(translated(
            "commands.test.run.running",
            vec![(tests.len() as i64).into()],
        ));
        let runner =
            GameTestRunner::from_info(tests)?.with_grid(grid(source, world, rows, false), false);
        self.start(runner, source, world)
    }

    pub fn stop(&mut self, world: &mut dyn GameTestWorld) {
        if let Some(mut runner) = self.runner.take() {
            self.ticker.clear(&mut runner, world);
            for (id, test) in runner.failed_tests.last_failed_tests() {
                self.failed.remember_failed_test(id.clone(), test.clone());
            }
        }
    }

    pub fn start(
        &mut self,
        mut runner: GameTestRunner,
        source: &TestCommandSource,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<i32> {
        self.stop(world);
        let batch_messages = BatchMessages::default();
        runner.add_batch_listener(batch_messages.clone());
        runner.start(world, &self.environments)?;
        batch_messages.send(world);
        self.batch_messages = Some(batch_messages);
        self.completed_summary = false;
        self.source = Some(source.clone());
        self.runner = Some(runner);
        Ok(1)
    }

    pub fn tick(&mut self, world: &mut dyn GameTestWorld) -> io::Result<()> {
        let Some(runner) = &mut self.runner else {
            return Ok(());
        };
        self.ticker.tick(
            runner,
            world,
            &self.functions,
            &self.environments,
            &mut self.reporter,
        )?;
        if let Some(messages) = &self.batch_messages {
            messages.send(world);
        }
        for (id, test) in runner.failed_tests.last_failed_tests() {
            self.failed.remember_failed_test(id.clone(), test.clone());
        }
        let tracker = &runner.tracker;
        if !self.completed_summary && tracker.is_done() && tracker.total_count() > 0 {
            self.completed_summary = true;
            world.send_message(translated(
                "commands.test.summary",
                vec![(tracker.total_count() as i64).into()],
            ));
            if tracker.has_failed_required() {
                world.send_message(translated(
                    "commands.test.summary.failed",
                    vec![(tracker.failed_required_count() as i64).into()],
                ));
            } else {
                world.send_message(translated(
                    "commands.test.summary.all_required_passed",
                    vec![],
                ));
            }
            if tracker.has_failed_optional() {
                world.send_message(translated(
                    "commands.test.summary.optional_failed",
                    vec![(tracker.failed_optional_count() as i64).into()],
                ));
            }
            if let Some(source) = &self.source {
                let dimensions = tracker
                    .tests()
                    .iter()
                    .map(|test| test.test.data().dimension.clone())
                    .collect();
                output_player_coordinates(source, &dimensions, world);
                output_test_coordinates(source, &dimensions, world);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
struct BatchMessages(std::rc::Rc<std::cell::RefCell<Vec<Component>>>);
impl BatchMessages {
    fn send(&self, world: &mut dyn GameTestWorld) {
        for message in self.0.borrow_mut().drain(..) {
            world.send_message(message);
        }
    }
}
impl GameTestBatchListener for BatchMessages {
    fn test_batch_starting(&mut self, batch: &GameTestBatch) {
        let name = match &batch.environment {
            super::EnvironmentHolder::Reference(id) => id.as_str(),
            super::EnvironmentHolder::Direct(_) => "[unregistered]",
        };
        self.0.borrow_mut().push(translated(
            "commands.test.batch.starting",
            vec![name.to_owned().into(), (batch.index as i64).into()],
        ));
    }
}

fn template_exists(
    world: &mut dyn GameTestWorld,
    source: &TestCommandSource,
    template: &TestId,
) -> bool {
    if world.structure_size(&source.dimension, template).is_some() {
        return true;
    }
    world.send_message(translated(
        "commands.test.error.structure_not_found",
        vec![template.to_string().into()],
    ));
    false
}

fn command_error(key: &str, args: Vec<TranslationArg>) -> io::Error {
    invalid(translated(key, args).get_string())
}
fn coords(pos: BlockPos) -> Vec<TranslationArg> {
    pos.into_iter().map(|n| i64::from(n).into()).collect()
}

fn source_position(source: &TestCommandSource) -> BlockPos {
    floor_pos(
        source
            .camera
            .as_ref()
            .map_or(source.position, |camera| camera.player_position),
    )
}

fn test_position(
    source: &TestCommandSource,
    world: &dyn GameTestWorld,
    dimension: &TestId,
) -> BlockPos {
    let [x, _, z] = source_position(source);
    [
        x,
        world.height(dimension, [x, 384, z], "world_surface"),
        z + 3,
    ]
}
fn grid(
    source: &TestCommandSource,
    world: &dyn GameTestWorld,
    rows: i32,
    clear: bool,
) -> StructureGridSpawner {
    let origins: std::collections::BTreeMap<_, _> = world
        .dimensions()
        .into_iter()
        .map(|dim| {
            let pos = test_position(source, world, &dim);
            (dim, pos)
        })
        .collect();
    let fallback = source_position(source);
    StructureGridSpawner::new(
        move |dim| origins.get(dim).copied().unwrap_or(fallback),
        rows,
        clear,
    )
}

fn show_pos(
    source: &TestCommandSource,
    world: &mut dyn GameTestWorld,
    variable: &str,
) -> io::Result<i32> {
    let camera = source
        .camera
        .as_ref()
        .ok_or_else(|| invalid("This command requires a player"))?;
    let absolute = camera
        .picked_block
        .unwrap_or_else(|| floor_pos(camera.eye + camera.look.scale(10.0)));
    let structure = [15, 250]
        .into_iter()
        .find_map(|radius| {
            StructureUtils::find_test_containing_pos(absolute, radius, &source.dimension, world)
        })
        .ok_or_else(|| {
            command_error(
                "commands.test.error.no_test_containing_pos",
                coords(absolute),
            )
        })?;
    let relative = subtract(absolute, structure.north_west());
    let [x, y, z] = relative;
    let component = translated("commands.test.coordinates", coords(relative)).with_style(Style {
        bold: Some(true),
        color: TextColor::named("green"),
        hover_event: Some(Box::new(HoverEvent::ShowText(translated(
            "commands.test.coordinates.copy",
            vec![],
        )))),
        click_event: Some(ClickEvent::CopyToClipboard(format!(
            "final BlockPos {variable} = new BlockPos({x}, {y}, {z});"
        ))),
        ..Style::EMPTY
    });
    world.send_message(translated(
        "commands.test.relative_position",
        vec![structure.test.to_string().into(), component.into()],
    ));
    world.highlight_test_position(absolute, relative);
    Ok(1)
}

fn locate(finder: &TestFinder<'_>, world: &mut dyn GameTestWorld) -> io::Result<i32> {
    world.send_message(translated("commands.test.locate.started", vec![]));
    let source = finder.source;
    let center = floor_pos(source.position);
    let ids: BTreeSet<_> = finder.find_tests().iter().map(|(id, _)| id).collect();
    let mut positions = finder.find_test_pos(world);
    for dim in world.dimensions() {
        positions.extend(
            StructureUtils::find_test_blocks(center, 250, &dim, world)
                .into_iter()
                .filter(|structure| ids.contains(&structure.test))
                .map(|structure| structure.anchor),
        );
    }
    let mut unique = BTreeSet::new();
    let mut dimensions = BTreeSet::new();
    let mut count = 0;
    for position in positions {
        if !unique.insert(position.clone()) {
            continue;
        }
        let Some(structure) = world.test_structure(&position) else {
            continue;
        };
        let direction = structure.rotation.direction(Direction::North);
        let teleport = offset(position.pos, direction.step().map(|n| n * 3));
        let yaw = match direction.opposite() {
            Direction::South => 0,
            Direction::West => 90,
            Direction::North => 180,
            _ => 270,
        };
        let [x, _, z] = subtract(center, position.pos);
        let distance = if position.dimension == source.dimension {
            (f64::from(x).hypot(f64::from(z)) as i32).to_string()
        } else {
            "N/A".into()
        };
        let mut coordinates = translated("chat.coordinates", coords(position.pos));
        coordinates.append_text(&format!(" ->[{}]", dimension_path(&position.dimension)));
        let message = styled_coords(coordinates, "green", &position.dimension, teleport, yaw, 0);
        world.send_message(translated(
            "commands.test.locate.found",
            vec![message.into(), distance.into()],
        ));
        dimensions.insert(position.dimension);
        count += 1;
    }
    if count == 0 {
        return Err(command_error(
            "commands.test.error.no_test_instances",
            vec![],
        ));
    }
    output_player_coordinates(source, &dimensions, world);
    world.send_message(translated(
        "commands.test.locate.done",
        vec![i64::from(count).into()],
    ));
    Ok(count)
}

fn dimension_path(dimension: &TestId) -> &str {
    dimension.as_str().split_once(':').unwrap().1
}
fn styled_coords(
    inner: Component,
    color: &str,
    dimension: &TestId,
    [x, y, z]: BlockPos,
    yaw: i32,
    pitch: i32,
) -> Component {
    let mut coordinates = Component::literal("[");
    coordinates.append(inner).append_text("]");
    coordinates.with_style(Style {
        color: TextColor::named(color),
        hover_event: Some(Box::new(HoverEvent::ShowText(translated(
            "chat.coordinates.tooltip",
            vec![],
        )))),
        click_event: Some(ClickEvent::SuggestCommand(format!(
            "/execute in {dimension} run tp @s {x} {y} {z} {yaw} {pitch}"
        ))),
        ..Style::EMPTY
    })
}

fn player_in_test_dimension(source: &TestCommandSource, dimensions: &BTreeSet<TestId>) -> bool {
    source.camera.is_some()
        && dimensions.len() == 1
        && source.dimension.as_str() == "minecraft:overworld"
        && dimensions.contains(&source.dimension)
}
fn output_player_coordinates(
    source: &TestCommandSource,
    dimensions: &BTreeSet<TestId>,
    world: &mut dyn GameTestWorld,
) {
    if player_in_test_dimension(source, dimensions) {
        return;
    }
    let Some(camera) = &source.camera else {
        return;
    };
    let pos = source_position(source);
    let mut args = coords(pos);
    args.push(dimension_path(&source.dimension).to_owned().into());
    world.send_message(styled_coords(
        translated("test.player.coordinates", args),
        "gold",
        &source.dimension,
        pos,
        camera.yaw.floor() as i32,
        camera.pitch.floor() as i32,
    ));
}

fn output_test_coordinates(
    source: &TestCommandSource,
    dimensions: &BTreeSet<TestId>,
    world: &mut dyn GameTestWorld,
) {
    if player_in_test_dimension(source, dimensions) {
        return;
    }
    for dimension in dimensions {
        let [x, y, z] = test_position(source, world, dimension);
        let pos = [x, y, z - 3];
        let mut args = coords(pos);
        args.push(dimension_path(dimension).to_owned().into());
        world.send_message(styled_coords(
            translated("test.run.coordinates", args),
            "yellow",
            dimension,
            pos,
            0,
            0,
        ));
    }
}
