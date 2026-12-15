//! Spark profiler command lifecycle and world statistics.
mod world;
pub use world::*;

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
    options.retain(|option| !arguments.contains(option));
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
        let Some(region) = region else {
            return Ok(if global {
                Self::GlobalTick
            } else {
                Self::Server
            });
        };
        let player = player.ok_or(SamplerError::PlayerRequired)?;
        let mut coordinates = Vec::new();
        for (index, coordinate) in region.split_terminator(' ').enumerate() {
            coordinates.push(if coordinate == "~" {
                if index % 2 == 0 { player.x } else { player.z }
            } else {
                coordinate
                    .parse()
                    .map_err(|_| SamplerError::InvalidRegion)?
            });
        }
        let (x1, z1, x2, z2) = match *coordinates.as_slice() {
            [x, z] => (x, z, x, z),
            [x1, z1, x2, z2] => (x1, z1, x2, z2),
            _ => return Err(SamplerError::InvalidRegion),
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
    InvalidRegion,
    TimeoutTooShort,
    TickCountingUnavailable,
    AlreadyRunning,
    NotRunning,
    LiveViewerUnavailable,
    ClientIdRequired,
    Backend(String),
}

/// The host supplies the actual sampler, Spark wire data, region pinning,
/// and viewer/storage services.
pub trait SamplerBackend {
    type Session;

    fn pin(&mut self, target: &ProfileTarget) -> Result<String, SamplerError>;
    fn unpin(&mut self) -> Result<(), SamplerError>;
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
            self.cancel()?;
        }
        options.timeout_seconds = options.timeout_seconds.filter(|&seconds| seconds != -1);
        options.ticks_over = options.ticks_over.filter(|&ticks| ticks != -1);
        if options.timeout_seconds.is_some_and(|seconds| seconds <= 10) {
            return Err(SamplerError::TimeoutTooShort);
        }
        if options.interval <= 0.0 {
            options.interval = self.backend.default_interval(options.mode);
        }
        let pinned = if target == ProfileTarget::Server {
            None
        } else {
            Some(self.backend.pin(&target)?)
        };
        if options.ticks_over.is_some() && !self.backend.supports_tick_counting() {
            if pinned.is_some() {
                self.backend.unpin()?;
            }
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
        let short = options.timeout_seconds.is_some_and(|seconds| seconds < 30);
        let session = match self.backend.start(&SamplingPlan {
            options,
            selection,
            grouping,
        }) {
            Ok(session) => session,
            Err(error) => {
                if pinned.is_some() {
                    self.backend.unpin()?;
                }
                return Err(error);
            }
        };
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
        Ok((id, short))
    }

    pub fn open(&mut self, options: &ExportOptions) -> Result<String, SamplerError> {
        if !self.backend.supports_live_viewer() {
            return Err(SamplerError::LiveViewerUnavailable);
        }
        let active = self.active.as_mut().ok_or(SamplerError::NotRunning)?;
        self.backend.open(&mut active.session, options)
    }

    pub fn trust_viewer(&mut self, ids: &[&str]) -> Result<Vec<bool>, SamplerError> {
        if ids.is_empty() {
            return Err(SamplerError::ClientIdRequired);
        }
        Ok(ids
            .iter()
            .map(|id| {
                let trusted = self.backend.trust_pending_key(id);
                if trusted && let Some(active) = self.active.as_mut() {
                    self.backend.notify_trusted(&mut active.session, id);
                }
                trusted
            })
            .collect())
    }

    fn take_session(&mut self) -> Result<Active<B::Session>, SamplerError> {
        if self.active.as_ref().ok_or(SamplerError::NotRunning)?.pinned {
            self.backend.unpin()?;
        }
        Ok(self.active.take().unwrap())
    }

    pub fn cancel(&mut self) -> Result<(), SamplerError> {
        let mut active = self.take_session()?;
        self.backend.stop(&mut active.session, true)
    }

    pub fn stop(&mut self, options: &ExportOptions) -> Result<ExportLocation, SamplerError> {
        let mut active = self.take_session()?;
        self.backend.stop(&mut active.session, false)?;
        self.export(&active.session, options)
    }

    pub fn poll_timeout(&mut self, now: Instant) -> Result<Option<ExportLocation>, SamplerError> {
        if self.info(now).and_then(|info| info.remaining) != Some(Duration::ZERO) {
            return Ok(None);
        }
        let options = self.active.as_ref().unwrap().auto_export.clone();
        self.stop(&options).map(Some)
    }

    /// Ignore completion callbacks belonging to a previously replaced session.
    pub fn completed(
        &mut self,
        id: u64,
        result: Result<(), SamplerError>,
    ) -> Result<Option<ExportLocation>, SamplerError> {
        if self.active.as_ref().is_none_or(|active| active.id != id) {
            return Ok(None);
        }
        let active = self.take_session()?;
        result?;
        if active.timeout.is_some() {
            self.export(&active.session, &active.auto_export).map(Some)
        } else {
            Ok(None)
        }
    }

    fn export(
        &mut self,
        session: &B::Session,
        options: &ExportOptions,
    ) -> Result<ExportLocation, SamplerError> {
        let data = self.backend.export(session, options)?;
        if !options.save_to_file
            && let Ok(url) = self.backend.upload(&data)
        {
            return Ok(ExportLocation::Viewer(url));
        }
        self.backend.save(&data).map(ExportLocation::File)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Backend(Vec<&'static str>);

    impl SamplerBackend for Backend {
        type Session = ();
        fn pin(&mut self, _: &ProfileTarget) -> Result<String, SamplerError> {
            self.0.push("pin");
            Ok("region-worker".into())
        }
        fn unpin(&mut self) -> Result<(), SamplerError> {
            self.0.push("unpin");
            Ok(())
        }
        fn default_interval(&self, _: SamplerMode) -> f64 {
            4.0
        }
        fn supports_tick_counting(&self) -> bool {
            true
        }
        fn start(&mut self, plan: &SamplingPlan) -> Result<(), SamplerError> {
            assert_eq!(plan.options.interval, 4.0);
            assert_eq!(
                plan.selection,
                ThreadSelection::Pinned("region-worker".into())
            );
            assert_eq!(plan.grouping, ThreadGrouping::Name);
            self.0.push("start");
            Ok(())
        }
        fn stop(&mut self, _: &mut (), cancel: bool) -> Result<(), SamplerError> {
            self.0.push(if cancel { "cancel" } else { "stop" });
            Ok(())
        }
        fn export(&mut self, _: &(), _: &ExportOptions) -> Result<Vec<u8>, SamplerError> {
            Ok(vec![1, 2])
        }
        fn upload(&mut self, _: &[u8]) -> Result<String, SamplerError> {
            self.0.push("upload");
            Err(SamplerError::Backend("offline".into()))
        }
        fn save(&mut self, data: &[u8]) -> Result<String, SamplerError> {
            assert_eq!(data, [1, 2]);
            self.0.push("save");
            Ok("a.sparkprofile".into())
        }
        fn open(&mut self, _: &mut (), _: &ExportOptions) -> Result<String, SamplerError> {
            Ok("viewer".into())
        }
        fn supports_live_viewer(&self) -> bool {
            true
        }
        fn trust_pending_key(&mut self, id: &str) -> bool {
            id == "pending"
        }
        fn notify_trusted(&mut self, _: &mut (), _: &str) {
            self.0.push("trusted");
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
            module.backend.0,
            [
                "cancel", "pin", "start", "trusted", "unpin", "stop", "upload", "save"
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
}
