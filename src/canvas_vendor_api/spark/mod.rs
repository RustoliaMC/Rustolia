//! Spark profiler command lifecycle and world statistics.
mod world;
pub use world::*;

use crate::canvas_runtime::util::parse_java_int;
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub const SAMPLER_ALIASES: [&str; 2] = ["profiler", "sampler"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Info,
    Open,
    TrustViewer,
    Cancel,
    Stop,
    Start,
}

pub fn profiler_action(subcommand: Option<&str>, flags: &[&str], raw_empty: bool) -> Action {
    for (name, action) in [
        ("info", Action::Info),
        ("open", Action::Open),
        ("trust-viewer", Action::TrustViewer),
        ("cancel", Action::Cancel),
        ("stop", Action::Stop),
        ("upload", Action::Stop),
        ("start", Action::Start),
    ] {
        if subcommand == Some(name) || flags.contains(&name) {
            return action;
        }
    }
    if raw_empty {
        Action::Info
    } else {
        Action::Start
    }
}

pub fn profiler_completions(arguments: &[&str]) -> Vec<&'static str> {
    let (prefix, before) = arguments
        .split_last()
        .map_or(("", &[][..]), |(&prefix, before)| (prefix, before));
    let mut options = match before.first().copied() {
        None => vec!["info", "start", "open", "stop", "cancel"],
        Some("stop" | "upload") => vec!["--comment", "--save-to-file"],
        Some("start") => vec![
            "--timeout",
            "--regex",
            "--combine-all",
            "--not-combined",
            "--interval",
            "--only-ticks-over",
            "--force-java-sampler",
            "--alloc",
            "--alloc-live-only",
        ],
        _ => Vec::new(),
    };
    if !before.is_empty() {
        options.retain(|option| !arguments.contains(option));
    }
    if before.first() == Some(&"start") {
        options.push("--thread");
        if !arguments.contains(&"--region") && !arguments.contains(&"--global-tick") {
            options.extend(["--region", "--global-tick"]);
        }
    }
    options.retain(|option| option.starts_with(prefix));
    options
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProfileTarget {
    Server,
    Region {
        world: String,
        min: (i32, i32),
        max: (i32, i32),
    },
    GlobalTick,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerPosition {
    pub world: String,
    pub x: i32,
    pub z: i32,
}

impl ProfileTarget {
    pub fn from_flags(
        region: Option<&str>,
        global: bool,
        player: Option<&PlayerPosition>,
    ) -> Result<Self, SamplerError> {
        Self::from_sender_flags(region, global, player.is_some(), player)
    }

    pub fn from_sender_flags(
        region: Option<&str>,
        global: bool,
        is_player: bool,
        player: Option<&PlayerPosition>,
    ) -> Result<Self, SamplerError> {
        let Some(region) = region else {
            return Ok(if global {
                Self::GlobalTick
            } else {
                Self::Server
            });
        };
        if !is_player {
            return Err(SamplerError::PlayerRequired);
        }
        let player = player.ok_or(SamplerError::PlayerUnavailable)?;
        let stripped = region.trim_end_matches(' ');
        let mut coordinates = Vec::new();
        if !stripped.is_empty() || region.is_empty() {
            for (index, coordinate) in stripped.split(' ').enumerate() {
                coordinates.push(if coordinate == "~" {
                    if index.is_multiple_of(2) {
                        player.x
                    } else {
                        player.z
                    }
                } else {
                    parse_java_int(coordinate)
                        .ok_or_else(|| SamplerError::InvalidCoordinate(coordinate.into()))?
                });
            }
        }
        let (x1, z1, x2, z2) = match *coordinates.as_slice() {
            [x, z] => (x, z, x, z),
            [x1, z1, x2, z2] => (x1, z1, x2, z2),
            _ => return Err(SamplerError::RegionArgumentCount(coordinates.len())),
        };
        Ok(Self::Region {
            world: player.world.clone(),
            min: (x1.min(x2), z1.min(z2)),
            max: (x1.max(x2), z1.max(z2)),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SamplerMode {
    Execution,
    Allocation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreadGrouping {
    Pool,
    Name,
    All,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThreadSelection {
    Default,
    All,
    Names(Vec<String>),
    Regex(Vec<String>),
    Pinned(String),
}

#[derive(Clone, Debug)]
pub struct SamplerOptions {
    pub timeout_seconds: Option<i32>,
    pub interval: f64,
    pub mode: SamplerMode,
    pub threads: Vec<String>,
    pub regex: bool,
    pub combine_all: bool,
    pub not_combined: bool,
    pub ticks_over: Option<i32>,
    pub ignore_sleeping: bool,
    pub force_java_sampler: bool,
    pub allocation_live_only: bool,
}

impl Default for SamplerOptions {
    fn default() -> Self {
        Self {
            timeout_seconds: None,
            interval: 0.0,
            mode: SamplerMode::Execution,
            threads: Vec::new(),
            regex: false,
            combine_all: false,
            not_combined: false,
            ticks_over: None,
            ignore_sleeping: false,
            force_java_sampler: false,
            allocation_live_only: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SamplingPlan {
    pub options: SamplerOptions,
    pub selection: ThreadSelection,
    pub grouping: ThreadGrouping,
}

#[derive(Clone, Debug, Default)]
pub struct ExportOptions {
    pub creator: String,
    pub comment: Option<String>,
    pub separate_parent_calls: bool,
    pub save_to_file: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExportLocation {
    Viewer(String),
    File(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SamplerError {
    PlayerRequired,
    PlayerUnavailable,
    InvalidRegion,
    InvalidCoordinate(String),
    RegionArgumentCount(usize),
    TimeoutTooShort,
    TickCountingUnavailable,
    AlreadyRunning,
    NotRunning,
    OpenNotRunning,
    LiveViewerUnavailable,
    ClientIdRequired,
    Backend(String),
}

impl std::fmt::Display for SamplerError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PlayerRequired => out.write_str("To perform a regionized profiler, you must be a player"),
            Self::PlayerUnavailable => out.write_str("Player is invalid, couldn't fetch"),
            Self::InvalidRegion => out.write_str("Expected 2 or 4 arguments"),
            Self::InvalidCoordinate(value) => write!(out, "For input string: \"{value}\""),
            Self::RegionArgumentCount(count) => write!(out, "Expected 2 or 4 arguments, got {count}"),
            Self::TimeoutTooShort => out.write_str("The specified timeout is not long enough for accurate results to be formed. Please choose a value greater than 10."),
            Self::TickCountingUnavailable => out.write_str("Tick counting is not supported!"),
            Self::AlreadyRunning => out.write_str("Profiler is already running!"),
            Self::NotRunning => out.write_str("There isn't an active profiler running."),
            Self::OpenNotRunning => out.write_str("The profiler isn't running!"),
            Self::LiveViewerUnavailable => out.write_str("The live viewer is not supported."),
            Self::ClientIdRequired => out.write_str("Please provide a client id with '--id <client id>'."),
            Self::Backend(message) => out.write_str(message),
        }
    }
}

impl std::error::Error for SamplerError {}

impl ExportOptions {
    pub fn from_flags(
        creator: impl Into<String>,
        comments: &[&str],
        separate_parent_calls: bool,
        save_to_file: bool,
    ) -> Self {
        Self {
            creator: creator.into(),
            comment: comments.first().map(|comment| (*comment).to_owned()),
            separate_parent_calls,
            save_to_file,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SamplerNotice {
    StoppingBackground,
    ShortTimeout,
    Starting,
    Running {
        mode: SamplerMode,
        asynchronous: bool,
    },
    Stopping {
        save_to_file: bool,
    },
    Completed,
    Cancelled,
    OperationFailed(SamplerError),
    UploadFailed(SamplerError),
    SaveFailed(SamplerError),
    LiveViewerFailed(SamplerError),
    Exported(ExportLocation),
}

impl SamplerNotice {
    pub fn message(&self) -> String {
        let text = match self {
            Self::StoppingBackground => {
                "Stopping the background profiler before starting... please wait"
            }
            Self::ShortTimeout => {
                "The accuracy of the output will significantly improve when the profiler is able to run for longer periods. Consider setting a timeout value over 30 seconds."
            }
            Self::Starting => "Starting a new profiler, please wait...",
            Self::Running { mode, asynchronous } => {
                let profiler = if *mode == SamplerMode::Allocation {
                    "Allocation Profiler"
                } else {
                    "Profiler"
                };
                let implementation = if *asynchronous {
                    "async"
                } else {
                    "built-in java"
                };
                return format!("{profiler} is now running! ({implementation})");
            }
            Self::Stopping { save_to_file: true } => {
                "Stopping the profiler & saving results, please wait..."
            }
            Self::Stopping {
                save_to_file: false,
            } => "Stopping the profiler & uploading results, please wait...",
            Self::Completed => "The active profiler has completed! Uploading results...",
            Self::Cancelled => "Profiler has been cancelled.",
            Self::OperationFailed(error) => {
                return format!("Profiler operation failed unexpectedly. Error: {error}");
            }
            Self::UploadFailed(_) => {
                "An error occurred whilst uploading the results. Attempting to save to disk instead."
            }
            Self::SaveFailed(_) => "An error occurred whilst saving the data.",
            Self::LiveViewerFailed(_) => "An error occurred whilst opening the live profiler.",
            Self::Exported(ExportLocation::Viewer(_)) => "Profiler stopped & upload complete!",
            Self::Exported(ExportLocation::File(_)) => "Profiler stopped & save complete!",
        };
        text.into()
    }
}

/// The host supplies the actual sampler, Spark wire data, region pinning,
/// and viewer/storage services.
pub trait SamplerBackend {
    type Session;

    fn pin(&mut self, target: &ProfileTarget) -> Result<String, SamplerError>;
    fn unpin(&mut self) -> Result<(), SamplerError>;

    /// A server-wide command can use an already pinned runner.
    fn active_pin_thread(&self) -> Option<String> {
        None
    }

    /// Clears the logical profiling state before the terminal callback,
    /// leaving physical unlinking and ticket release to unpin.
    fn clear_active_pin(&mut self) -> Result<(), SamplerError> {
        Ok(())
    }

    fn notice(&mut self, _notice: SamplerNotice) {}

    fn is_async_sampler(&self, _session: &Self::Session) -> bool {
        false
    }

    fn record_activity(&mut self, _creator: &str, _description: &str, _location: &ExportLocation) {}
    fn default_interval(&self, mode: SamplerMode) -> f64;
    fn supports_tick_counting(&self) -> bool;
    fn start(&mut self, plan: &SamplingPlan) -> Result<Self::Session, SamplerError>;
    fn stop(&mut self, session: &mut Self::Session, cancel: bool) -> Result<(), SamplerError>;
    fn export(
        &mut self,
        session: &Self::Session,
        options: &ExportOptions,
    ) -> Result<Vec<u8>, SamplerError>;
    fn upload(&mut self, data: &[u8]) -> Result<String, SamplerError>;
    fn save(&mut self, data: &[u8]) -> Result<String, SamplerError>;
    fn open(
        &mut self,
        session: &mut Self::Session,
        options: &ExportOptions,
    ) -> Result<String, SamplerError>;
    fn supports_live_viewer(&self) -> bool;
    fn trust_pending_key(&mut self, id: &str) -> bool;
    fn notify_trusted(&mut self, session: &mut Self::Session, id: &str);
}

struct Active<S> {
    id: u64,
    session: S,
    started: Instant,
    timeout: Option<Duration>,
    pinned: bool,
    background: bool,
    auto_export: ExportOptions,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SamplerInfo {
    pub id: u64,
    pub elapsed: Duration,
    pub remaining: Option<Duration>,
    pub background: bool,
}

pub struct SamplerModule<B: SamplerBackend> {
    backend: B,
    active: Option<Active<B::Session>>,
    next: u64,
}

impl<B: SamplerBackend> SamplerModule<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            active: None,
            next: 0,
        }
    }

    pub fn use_background_session(
        &mut self,
        session: B::Session,
        now: Instant,
    ) -> Result<u64, SamplerError> {
        if self.active.is_some() {
            return Err(SamplerError::AlreadyRunning);
        }
        let id = self.next;
        self.next += 1;
        self.active = Some(Active {
            id,
            session,
            started: now,
            timeout: None,
            pinned: false,
            background: true,
            auto_export: ExportOptions::default(),
        });
        Ok(id)
    }

    pub fn info(&self, now: Instant) -> Option<SamplerInfo> {
        let active = self.active.as_ref()?;
        let elapsed = now.saturating_duration_since(active.started);
        Some(SamplerInfo {
            id: active.id,
            elapsed,
            remaining: active
                .timeout
                .map(|timeout| timeout.saturating_sub(elapsed)),
            background: active.background,
        })
    }

    pub fn start(
        &mut self,
        now: Instant,
        target: ProfileTarget,
        mut options: SamplerOptions,
        auto_export: ExportOptions,
    ) -> Result<(u64, bool), SamplerError> {
        if let Some(active) = &self.active {
            if !active.background {
                return Err(SamplerError::AlreadyRunning);
            }
            self.backend.notice(SamplerNotice::StoppingBackground);
            let background = self.active.as_mut().expect("background sampler");
            self.backend.stop(&mut background.session, true)?;
            self.active = None;
        }
        options.timeout_seconds = options.timeout_seconds.filter(|&seconds| seconds != -1);
        options.ticks_over = options.ticks_over.filter(|&ticks| ticks != -1);
        if options.timeout_seconds.is_some_and(|seconds| seconds <= 10) {
            return Err(SamplerError::TimeoutTooShort);
        }
        let short = options.timeout_seconds.is_some_and(|seconds| seconds < 30);
        if short {
            self.backend.notice(SamplerNotice::ShortTimeout);
        }
        let mut seen = HashSet::new();
        options.threads.retain(|thread| seen.insert(thread.clone()));
        if options.interval <= 0.0 {
            options.interval = self.backend.default_interval(options.mode);
        }
        let pinned = if target == ProfileTarget::Server {
            self.backend.active_pin_thread()
        } else {
            Some(self.backend.pin(&target)?)
        };
        if options.ticks_over.is_some()
            && (pinned.is_none() || !self.backend.supports_tick_counting())
        {
            return Err(SamplerError::TickCountingUnavailable);
        }
        let selection = match &pinned {
            Some(thread) => ThreadSelection::Pinned(thread.clone()),
            None if options.threads.is_empty() => ThreadSelection::Default,
            None if options.threads.iter().any(|thread| thread == "*") => ThreadSelection::All,
            None if options.regex => ThreadSelection::Regex(options.threads.clone()),
            None => ThreadSelection::Names(options.threads.clone()),
        };
        let grouping = if pinned.is_some() {
            ThreadGrouping::Name
        } else if options.combine_all {
            ThreadGrouping::All
        } else if options.not_combined {
            ThreadGrouping::Name
        } else {
            ThreadGrouping::Pool
        };
        let timeout = options
            .timeout_seconds
            .map(|seconds| Duration::from_secs(seconds as u64));
        self.backend.notice(SamplerNotice::Starting);
        let mode = options.mode;
        let session = self.backend.start(&SamplingPlan {
            options,
            selection,
            grouping,
        })?;
        let asynchronous = self.backend.is_async_sampler(&session);
        let id = self.next;
        self.next += 1;
        self.active = Some(Active {
            id,
            session,
            started: now,
            timeout,
            pinned: pinned.is_some(),
            background: false,
            auto_export,
        });
        self.backend
            .notice(SamplerNotice::Running { mode, asynchronous });
        Ok((id, short))
    }

    pub fn open(&mut self, options: &ExportOptions) -> Result<String, SamplerError> {
        if !self.backend.supports_live_viewer() {
            return Err(SamplerError::LiveViewerUnavailable);
        }
        let active = self.active.as_mut().ok_or(SamplerError::OpenNotRunning)?;
        let result = self.backend.open(&mut active.session, options);
        match &result {
            Ok(url) => self.backend.record_activity(
                &options.creator,
                "Profiler (live)",
                &ExportLocation::Viewer(url.clone()),
            ),
            Err(error) => self
                .backend
                .notice(SamplerNotice::LiveViewerFailed(error.clone())),
        }
        result
    }

    pub fn trust_viewer(&mut self, ids: &[&str]) -> Result<Vec<bool>, SamplerError> {
        if ids.is_empty() {
            return Err(SamplerError::ClientIdRequired);
        }
        let mut seen = HashSet::new();
        Ok(ids
            .iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .map(|id| {
                let trusted = self.backend.trust_pending_key(id);
                if trusted && let Some(active) = self.active.as_mut() {
                    self.backend.notify_trusted(&mut active.session, id);
                }
                trusted
            })
            .collect())
    }

    fn finish<T>(
        &mut self,
        callback: impl FnOnce(&mut Self, Active<B::Session>) -> Result<T, SamplerError>,
    ) -> Result<T, SamplerError> {
        let pinned = self.active.as_ref().ok_or(SamplerError::NotRunning)?.pinned
            || self.backend.active_pin_thread().is_some();
        if pinned {
            self.backend.clear_active_pin()?;
        }
        let active = self.active.take().expect("checked active sampler");
        let result = callback(self, active);
        if pinned {
            let unpin = self.backend.unpin();
            if result.is_ok() {
                unpin?;
            }
        }
        result
    }

    pub fn cancel(&mut self) -> Result<(), SamplerError> {
        self.finish(|module, mut active| {
            module.backend.stop(&mut active.session, true)?;
            module.backend.notice(SamplerNotice::Cancelled);
            Ok(())
        })
    }

    pub fn stop(&mut self, options: &ExportOptions) -> Result<ExportLocation, SamplerError> {
        self.finish(|module, mut active| {
            module.backend.stop(&mut active.session, false)?;
            module.backend.notice(SamplerNotice::Stopping {
                save_to_file: options.save_to_file,
            });
            module.export(&active.session, options)
        })
    }

    pub fn poll_timeout(&mut self, now: Instant) -> Result<Option<ExportLocation>, SamplerError> {
        if self.info(now).and_then(|info| info.remaining) != Some(Duration::ZERO) {
            return Ok(None);
        }
        self.finish(|module, mut active| {
            module.backend.stop(&mut active.session, false)?;
            module.backend.notice(SamplerNotice::Completed);
            module.export(&active.session, &active.auto_export)
        })
        .map(Some)
    }

    /// Ignore completion callbacks belonging to a previously replaced session.
    pub fn completed(
        &mut self,
        id: u64,
        result: Result<(), SamplerError>,
    ) -> Result<Option<ExportLocation>, SamplerError> {
        let Some(active) = self.active.as_ref().filter(|active| active.id == id) else {
            return Ok(None);
        };
        if active.timeout.is_none() && result.is_ok() {
            self.active = None;
            return Ok(None);
        }
        self.finish(|module, active| {
            if let Err(error) = result {
                module
                    .backend
                    .notice(SamplerNotice::OperationFailed(error.clone()));
                return Err(error);
            }
            module.backend.notice(SamplerNotice::Completed);
            module
                .export(&active.session, &active.auto_export)
                .map(Some)
        })
    }

    fn export(
        &mut self,
        session: &B::Session,
        options: &ExportOptions,
    ) -> Result<ExportLocation, SamplerError> {
        let data = self.backend.export(session, options)?;
        if !options.save_to_file {
            match self.backend.upload(&data) {
                Ok(url) => return Ok(self.exported(options, ExportLocation::Viewer(url))),
                Err(error) => self.backend.notice(SamplerNotice::UploadFailed(error)),
            }
        }
        match self.backend.save(&data) {
            Ok(file) => Ok(self.exported(options, ExportLocation::File(file))),
            Err(error) => {
                self.backend
                    .notice(SamplerNotice::SaveFailed(error.clone()));
                Err(error)
            }
        }
    }

    fn exported(&mut self, options: &ExportOptions, location: ExportLocation) -> ExportLocation {
        self.backend
            .notice(SamplerNotice::Exported(location.clone()));
        self.backend
            .record_activity(&options.creator, "Profiler", &location);
        location
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Backend {
        events: Vec<&'static str>,
        notice: Vec<SamplerNotice>,
        plans: Vec<SamplingPlan>,
        pin: Option<String>,
        no_tick_hook: bool,
        no_viewer: bool,
        fail_save: bool,
        exported: Vec<ExportOptions>,
    }

    impl SamplerBackend for Backend {
        type Session = ();

        fn pin(&mut self, _: &ProfileTarget) -> Result<String, SamplerError> {
            self.events.push("pin");
            self.pin = Some("region-worker".into());
            Ok("region-worker".into())
        }

        fn active_pin_thread(&self) -> Option<String> {
            self.pin.clone()
        }

        fn clear_active_pin(&mut self) -> Result<(), SamplerError> {
            self.events.push("clear");
            self.pin = None;
            Ok(())
        }

        fn unpin(&mut self) -> Result<(), SamplerError> {
            assert!(self.pin.is_none());
            self.events.push("unpin");
            Ok(())
        }

        fn notice(&mut self, notice: SamplerNotice) {
            if matches!(notice, SamplerNotice::OperationFailed(_)) {
                assert!(self.pin.is_none());
                self.events.push("operation-failed");
            }
            self.notice.push(notice);
        }

        fn default_interval(&self, _: SamplerMode) -> f64 {
            4.0
        }

        fn supports_tick_counting(&self) -> bool {
            !self.no_tick_hook
        }

        fn start(&mut self, plan: &SamplingPlan) -> Result<(), SamplerError> {
            self.plans.push(plan.clone());
            self.events.push("start");
            Ok(())
        }

        fn stop(&mut self, _: &mut (), cancel: bool) -> Result<(), SamplerError> {
            self.events.push(if cancel { "cancel" } else { "stop" });
            Ok(())
        }

        fn export(&mut self, _: &(), options: &ExportOptions) -> Result<Vec<u8>, SamplerError> {
            assert!(self.pin.is_none());
            self.exported.push(options.clone());
            self.events.push("export");
            Ok(vec![1, 2])
        }

        fn upload(&mut self, _: &[u8]) -> Result<String, SamplerError> {
            self.events.push("upload");
            Err(SamplerError::Backend("offline".into()))
        }

        fn save(&mut self, data: &[u8]) -> Result<String, SamplerError> {
            assert_eq!(data, [1, 2]);
            self.events.push("save");
            if self.fail_save {
                return Err(SamplerError::Backend("disk full".into()));
            }
            Ok("a.sparkprofile".into())
        }

        fn open(&mut self, _: &mut (), _: &ExportOptions) -> Result<String, SamplerError> {
            Ok("viewer".into())
        }

        fn supports_live_viewer(&self) -> bool {
            !self.no_viewer
        }

        fn trust_pending_key(&mut self, id: &str) -> bool {
            id == "pending"
        }

        fn notify_trusted(&mut self, _: &mut (), _: &str) {
            self.events.push("trusted");
        }
    }

    #[test]
    fn profiler_pinning_timeout_export_and_stale_completion() {
        let mut module = SamplerModule::new(Backend::default());
        let now = Instant::now();
        let player = PlayerPosition {
            world: "world".into(),
            x: -1,
            z: 7,
        };
        let target = ProfileTarget::from_flags(Some("~ ~ -10 4"), true, Some(&player)).unwrap();
        assert_eq!(
            target,
            ProfileTarget::Region {
                world: "world".into(),
                min: (-10, 4),
                max: (-1, 7)
            }
        );
        let background = module.use_background_session((), now).unwrap();
        let (id, short) = module
            .start(
                now,
                target,
                SamplerOptions {
                    timeout_seconds: Some(20),
                    ..Default::default()
                },
                ExportOptions::default(),
            )
            .unwrap();
        assert!(short);
        assert_eq!(module.completed(background, Ok(())), Ok(None));
        assert_eq!(module.info(now).unwrap().id, id);
        assert_eq!(
            module.trust_viewer(&["pending", "other"]),
            Ok(vec![true, false])
        );
        assert_eq!(module.open(&ExportOptions::default()), Ok("viewer".into()));
        assert_eq!(
            module.poll_timeout(now + Duration::from_secs(20)),
            Ok(Some(ExportLocation::File("a.sparkprofile".into())))
        );
        assert_eq!(
            module.backend.events,
            [
                "cancel", "pin", "start", "trusted", "clear", "stop", "export", "upload", "save",
                "unpin"
            ]
        );
        assert!(module.info(now).is_none());
    }

    #[test]
    fn profiler_alias_and_flag_precedence() {
        assert_eq!(
            profiler_action(Some("upload"), &["open"], false),
            Action::Open
        );
        assert_eq!(profiler_action(Some("upload"), &[], false), Action::Stop);
        assert_eq!(profiler_action(None, &[], true), Action::Info);
        assert_eq!(
            profiler_completions(&["start", "--region", "--g"]),
            Vec::<&str>::new()
        );
        assert_eq!(
            profiler_completions(&["start", "--thread", "--th"]),
            ["--thread"]
        );
    }

    #[test]
    fn region_arguments_match_java_space_splitting_and_player_errors() {
        let player = PlayerPosition {
            world: "nether".into(),
            x: -2,
            z: 9,
        };
        assert_eq!(
            ProfileTarget::from_sender_flags(Some("~ ~"), true, false, None),
            Err(SamplerError::PlayerRequired)
        );
        assert_eq!(
            ProfileTarget::from_sender_flags(Some("~ ~"), true, true, None),
            Err(SamplerError::PlayerUnavailable)
        );
        assert_eq!(
            ProfileTarget::from_flags(None, true, None),
            Ok(ProfileTarget::GlobalTick)
        );
        assert_eq!(
            ProfileTarget::from_flags(Some("+٢ ~  "), false, Some(&player)),
            Ok(ProfileTarget::Region {
                world: "nether".into(),
                min: (2, 9),
                max: (2, 9)
            })
        );
        for raw in ["~  ~", " ~ ~"] {
            assert_eq!(
                ProfileTarget::from_flags(Some(raw), false, Some(&player))
                    .unwrap_err()
                    .to_string(),
                "For input string: \"\""
            );
        }
        assert_eq!(
            ProfileTarget::from_flags(Some("1 2 3"), false, Some(&player))
                .unwrap_err()
                .to_string(),
            "Expected 2 or 4 arguments, got 3"
        );
        assert_eq!(profiler_completions(&["info"]), ["info"]);
        assert_eq!(
            profiler_completions(&["upload", "--comment", "--s"]),
            ["--save-to-file"]
        );
    }

    #[test]
    fn start_enforces_timeout_and_regional_tick_hook_and_prefers_pinned_runner() {
        let now = Instant::now();
        let mut module = SamplerModule::new(Backend::default());
        assert_eq!(
            module.start(
                now,
                ProfileTarget::Server,
                SamplerOptions {
                    timeout_seconds: Some(10),
                    ..Default::default()
                },
                ExportOptions::default()
            ),
            Err(SamplerError::TimeoutTooShort)
        );
        let mut options = SamplerOptions {
            timeout_seconds: Some(-1),
            threads: vec!["*".into(), "ignored".into(), "*".into()],
            combine_all: true,
            not_combined: true,
            regex: true,
            ticks_over: Some(20),
            force_java_sampler: true,
            ignore_sleeping: true,
            allocation_live_only: true,
            mode: SamplerMode::Allocation,
            ..Default::default()
        };
        assert_eq!(
            module.start(
                now,
                ProfileTarget::Server,
                options.clone(),
                ExportOptions::default()
            ),
            Err(SamplerError::TickCountingUnavailable)
        );
        module.backend.pin = Some("existing-worker".into());
        module.backend.no_tick_hook = true;
        assert_eq!(
            module.start(
                now,
                ProfileTarget::Server,
                options.clone(),
                ExportOptions::default()
            ),
            Err(SamplerError::TickCountingUnavailable)
        );
        module.backend.no_tick_hook = false;
        module
            .start(
                now,
                ProfileTarget::Server,
                options.clone(),
                ExportOptions::default(),
            )
            .unwrap();
        let plan = &module.backend.plans[0];
        assert_eq!(
            plan.selection,
            ThreadSelection::Pinned("existing-worker".into())
        );
        assert_eq!(plan.grouping, ThreadGrouping::Name);
        assert_eq!(plan.options.timeout_seconds, None);
        assert_eq!(plan.options.ticks_over, Some(20));
        assert_eq!(plan.options.threads, ["*", "ignored"]);
        assert_eq!(plan.options.interval, 4.0);
        assert!(
            plan.options.ignore_sleeping
                && plan.options.force_java_sampler
                && plan.options.allocation_live_only
        );
        module.cancel().unwrap();
        assert_eq!(module.backend.events, ["start", "clear", "cancel", "unpin"]);

        options.ticks_over = Some(-1);
        module
            .start(
                now,
                ProfileTarget::Server,
                options,
                ExportOptions::default(),
            )
            .unwrap();
        let plan = &module.backend.plans[1];
        assert_eq!(plan.selection, ThreadSelection::All);
        assert_eq!(plan.grouping, ThreadGrouping::All);
        assert_eq!(plan.options.ticks_over, None);
    }

    #[test]
    fn completion_exports_once_and_unpins_after_failure_report_or_local_save() {
        let mut module = SamplerModule::new(Backend {
            no_viewer: true,
            ..Backend::default()
        });
        let now = Instant::now();
        let options = SamplerOptions {
            timeout_seconds: Some(12),
            ..Default::default()
        };
        let export = ExportOptions::from_flags("Alex", &["first", "ignored"], true, true);
        assert_eq!(
            module.open(&export),
            Err(SamplerError::LiveViewerUnavailable)
        );
        let (id, _) = module
            .start(
                now,
                ProfileTarget::GlobalTick,
                options.clone(),
                export.clone(),
            )
            .unwrap();
        assert_eq!(module.poll_timeout(now + Duration::from_secs(11)), Ok(None));
        assert_eq!(
            module.completed(id, Ok(())),
            Ok(Some(ExportLocation::File("a.sparkprofile".into())))
        );
        assert_eq!(module.completed(id, Ok(())), Ok(None));
        assert_eq!(
            module.backend.events,
            ["pin", "start", "clear", "export", "save", "unpin"]
        );
        assert_eq!(module.backend.exported[0].comment.as_deref(), Some("first"));
        assert_eq!(module.backend.exported[0].creator, "Alex");
        assert!(module.backend.exported[0].separate_parent_calls);
        assert!(module.backend.notice.contains(&SamplerNotice::ShortTimeout));
        assert!(module.backend.notice.contains(&SamplerNotice::Completed));

        let (id, _) = module
            .start(now, ProfileTarget::GlobalTick, options, export)
            .unwrap();
        let failed = SamplerError::Backend("failed".into());
        assert_eq!(
            module.completed(id, Err(failed.clone())),
            Err(failed.clone())
        );
        assert!(module.backend.events.ends_with(&[
            "pin",
            "start",
            "clear",
            "operation-failed",
            "unpin"
        ]));
        assert_eq!(
            SamplerNotice::OperationFailed(failed).message(),
            "Profiler operation failed unexpectedly. Error: failed"
        );
    }
}
