use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::chat::Component;

use super::{
    EnvironmentRegistry, GameTestBatch, GameTestBatchFactory, GameTestInfo, GameTestRunner,
    GameTestTicker, GameTestWorld, GlobalTestReporter, JUnitLikeTestReporter, MultipleTestTracker,
    RetryOptions, Rotation, StructureGridSpawner, TestFunctionRegistry, TestId,
    TestInstanceRegistry, TestReporter, TestSelector, data::invalid,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTestMainUtil {
    pub universe: PathBuf,
    pub report: Option<PathBuf>,
    pub tests: Option<String>,
    pub verify: bool,
    pub repeat_count: i32,
    pub packs: Option<PathBuf>,
    pub help: bool,
}

impl Default for GameTestMainUtil {
    fn default() -> Self {
        Self {
            universe: "gametestserver".into(),
            report: None,
            tests: None,
            verify: false,
            repeat_count: 1,
            packs: None,
            help: false,
        }
    }
}

impl GameTestMainUtil {
    pub const LEVEL_NAME: &'static str = "gametestworld";

    pub fn parse<'a>(args: impl IntoIterator<Item = &'a str>) -> io::Result<Self> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let (name, inline) = arg
                .split_once('=')
                .map_or((arg, None), |(name, value)| (name, Some(value)));
            let mut value = || {
                inline
                    .or_else(|| args.next())
                    .ok_or_else(|| invalid(format!("{name} requires an argument")))
            };
            match name {
                "--help" => options.help = true,
                "--universe" => options.universe = value()?.into(),
                "--report" => options.report = Some(value()?.into()),
                "--tests" => options.tests = Some(value()?.into()),
                "--verify" => options.verify = value()?.eq_ignore_ascii_case("true"),
                "--repeatCount" => options.repeat_count = value()?.parse().map_err(invalid)?,
                "--packs" => options.packs = Some(value()?.into()),
                _ => {}
            }
        }
        if !options.help && options.verify && options.tests.is_none() {
            return Err(invalid(
                "Please specify a test selection to run the verify option",
            ));
        }
        Ok(options)
    }

    /// Reset the explicitly selected disposable universe and install its datapacks.
    pub fn prepare_universe(&self, on_created: impl FnOnce(&Path)) -> io::Result<()> {
        match fs::symlink_metadata(&self.universe) {
            Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(&self.universe)?,
            Ok(_) => return Err(invalid("The test universe must be a directory")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        fs::create_dir_all(&self.universe)?;
        on_created(&self.universe);
        if let Some(packs) = &self.packs {
            let target = self.universe.join(Self::LEVEL_NAME).join("datapacks");
            fs::create_dir_all(&target)?;
            let entries = match fs::read_dir(packs) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error),
            };
            for entry in entries {
                let entry = entry?;
                let path = entry.path();
                let destination = target.join(entry.file_name());
                if entry.file_type()?.is_dir() && path.join("pack.mcmeta").is_file() {
                    copy_pack(&path, &destination)?;
                } else if entry.file_type()?.is_file()
                    && path.extension().is_some_and(|ext| ext == "zip")
                {
                    fs::copy(path, destination)?;
                }
            }
        }
        Ok(())
    }

    pub fn reporter(&self) -> GlobalTestReporter {
        let mut reporter = GlobalTestReporter::default();
        if let Some(path) = &self.report {
            reporter.replace_with(JUnitLikeTestReporter::new(path));
        }
        reporter
    }
}

fn copy_pack(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_pack(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Standalone server lifecycle driven by a world host. Canvas disables its
/// native MinecraftServer initialization and ticking under region threading.
pub struct GameTestServer {
    pub runner: GameTestRunner,
    ticker: GameTestTicker,
    reporter: GlobalTestReporter,
    game_time: u64,
    exit_code: Option<i32>,
}

impl GameTestServer {
    pub const POSITION_RANGE: i32 = 14_999_992;
    pub const PROGRESS_REPORT_INTERVAL: u64 = 20;
    pub const CRASH_EXIT_CODE: i32 = 1;

    pub fn native_region_threaded_server() -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Unsupported in region threading",
        ))
    }

    pub fn get_tests_for_selection(
        registry: &TestInstanceRegistry,
        selection: &str,
    ) -> Vec<super::SelectedTest> {
        let pattern = selection
            .split(|ch: char| {
                !crate::command_args::resources::identifier_char(ch) && !matches!(ch, '*' | '?')
            })
            .next()
            .unwrap_or_default();
        let selector = TestSelector::from_pattern(pattern);
        registry
            .iter()
            .filter(|(id, _)| selector.matches(id))
            .map(|(id, test)| (id.clone(), test.clone()))
            .collect()
    }

    pub fn evaluate_tests_to_run(
        options: &GameTestMainUtil,
        registry: &TestInstanceRegistry,
        world: &dyn GameTestWorld,
    ) -> io::Result<Vec<GameTestBatch>> {
        let selection = options.tests.as_deref();
        let selected = if let Some(selection) = selection {
            Self::get_tests_for_selection(registry, selection)
        } else {
            registry
                .iter()
                .map(|(id, test)| (id.clone(), test.clone()))
                .collect()
        };
        let tests: Vec<_> = selected
            .into_iter()
            .filter(|(_, test)| !test.data().manual_only)
            .collect();
        if tests.is_empty()
            && let Some(selection) = selection
        {
            return Err(invalid(format!(
                "Test selection matcher ({selection}) found no tests"
            )));
        }
        GameTestBatchFactory::divide_into_batches(tests, world, |id, test| {
            if selection.is_some() && options.verify {
                Rotation::ALL
                    .into_iter()
                    .flat_map(|rotation| {
                        let id = &id;
                        let test = &test;
                        (0..100).map(move |_| {
                            GameTestInfo::new(
                                id.clone(),
                                test.clone(),
                                rotation,
                                RetryOptions::NO_RETRIES,
                            )
                        })
                    })
                    .collect()
            } else {
                let copies = if selection.is_some() {
                    options.repeat_count.max(1)
                } else {
                    1
                };
                (0..copies)
                    .map(|_| GameTestBatchFactory::direct(id.clone(), test.clone()))
                    .collect()
            }
        })
    }

    pub fn create(
        options: &GameTestMainUtil,
        registry: &TestInstanceRegistry,
        world: &mut dyn GameTestWorld,
        environments: &EnvironmentRegistry,
        mut position: impl FnMut(i32, i32) -> i32,
    ) -> io::Result<Self> {
        let start = [
            position(-Self::POSITION_RANGE, Self::POSITION_RANGE),
            4,
            position(-Self::POSITION_RANGE, Self::POSITION_RANGE),
        ];
        let overworld: TestId = "minecraft:overworld".parse().unwrap();
        let batches = Self::evaluate_tests_to_run(options, registry, world)?;
        world.set_test_respawn(&overworld, start);
        let grid =
            StructureGridSpawner::new(move |_| start, GameTestRunner::DEFAULT_TESTS_PER_ROW, false);
        let mut runner = GameTestRunner::from_batches(batches).with_grid(grid, false);
        world.send_message(Component::literal(format!(
            "{} tests are now running at position {}, {}, {}!",
            runner.initial_count(),
            start[0],
            start[1],
            start[2]
        )));
        runner.start(world, environments)?;
        Ok(Self {
            runner,
            ticker: GameTestTicker::default(),
            reporter: options.reporter(),
            game_time: 0,
            exit_code: None,
        })
    }

    pub fn tick(
        &mut self,
        world: &mut dyn GameTestWorld,
        functions: &TestFunctionRegistry,
        environments: &EnvironmentRegistry,
    ) -> io::Result<Option<i32>> {
        if self.exit_code.is_some() {
            return Ok(self.exit_code);
        }
        self.ticker.tick(
            &mut self.runner,
            world,
            functions,
            environments,
            &mut self.reporter,
        )?;
        self.game_time += 1;
        let tracked = self.runner.tracker.tests()[..self.runner.initial_count()].to_vec();
        let tracker = MultipleTestTracker::new(tracked);
        if self
            .game_time
            .is_multiple_of(Self::PROGRESS_REPORT_INTERVAL)
            || tracker.is_done()
        {
            world.send_message(Component::literal(tracker.progress_bar()));
        }
        if tracker.is_done() {
            self.ticker.clear(&mut self.runner, world);
            self.reporter.finish()?;
            self.exit_code = Some(tracker.failed_required_count() as i32);
        }
        Ok(self.exit_code)
    }
}
