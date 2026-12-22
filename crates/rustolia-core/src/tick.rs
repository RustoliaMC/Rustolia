//! Per-handle tick controls from Canvas's ScheduledHandleTickState and TickRegionScheduler
//! in canvas-server/minecraft-patches/base/0004-Region-Threading.patch.
//!
//! Only the owner drains the queue. Other threads can post actions through a
//! cloned TickSender. The caller supplies the handle's tick count and timestamps
//! so the same state machine works with a real clock or a recorded trace.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::sync::{Arc, Mutex, OnceLock};

pub const DEFAULT_OVERLOADED_LOG_MILLIS: i64 = 5_000;
const UNSET: i64 = i64::MIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickWindow {
    FiveSeconds,
    FifteenSeconds,
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
}

impl TickWindow {
    pub const ALL: [Self; 5] = [
        Self::FiveSeconds,
        Self::FifteenSeconds,
        Self::OneMinute,
        Self::FiveMinutes,
        Self::FifteenMinutes,
    ];

    pub const fn seconds(self) -> i32 {
        match self {
            Self::FiveSeconds => 5,
            Self::FifteenSeconds => 15,
            Self::OneMinute => 60,
            Self::FiveMinutes => 300,
            Self::FifteenMinutes => 900,
        }
    }
}

/// Monotonic timestamps in the scheduler's epoch. A running tick has no end yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickTime {
    pub number: i64,
    pub start_ns: i64,
    pub end_ns: Option<i64>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickTimeSnapshot {
    pub running: Option<TickTime>,
    pub completed: Option<TickTime>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickRate {
    tps: f32,
    interval_ns: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InvalidTickRate(pub f32);

impl fmt::Display for InvalidTickRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid tick rate {} TPS", self.0)
    }
}

impl std::error::Error for InvalidTickRate {}

impl TickRate {
    pub const MIN: f32 = 0.01;
    pub const MAX: f32 = 10_000.0;

    /// Runtime setTickRate. Java's Math.round(float) returns an int *before*
    /// widening to long, so very slow rates saturate at i32::MAX nanoseconds.
    pub fn new(tps: f32) -> Result<Self, InvalidTickRate> {
        if !(Self::MIN..=Self::MAX).contains(&tps) {
            return Err(InvalidTickRate(tps));
        }
        let interval_ns = i64::from((1_000_000_000.0 / tps).round() as i32);
        Ok(Self { tps, interval_ns })
    }

    /// Startup defaultTickRate uses a direct float-to-long cast. Reject
    /// non-finite rates and zero-length periods before scheduler division.
    pub fn from_config(tps: f32) -> Result<Self, InvalidTickRate> {
        let interval_ns = (1_000_000_000.0 / tps) as i64;
        if !tps.is_finite() || tps <= 0.0 || interval_ns <= 0 {
            return Err(InvalidTickRate(tps));
        }
        Ok(Self { tps, interval_ns })
    }

    pub fn tps(self) -> f32 {
        self.tps
    }

    pub fn interval_ns(self) -> i64 {
        self.interval_ns
    }
}

impl Default for TickRate {
    fn default() -> Self {
        Self::from_config(20.0).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pause,
    Play,
    Walk,
    Sprint(i64),
    Step(u32),
    StopStepping,
}

#[derive(Clone, Debug)]
pub struct TickSender(Arc<Control>);

// The owner publishes applied state at tick boundaries. Observers can read
// it even while the handle is claimed, without reaching into the tick.
#[derive(Debug)]
struct Control {
    sender: Sender<(Action, Origin)>,
    frozen: AtomicBool,
    sprinting: AtomicBool,
    times: OnceLock<Mutex<TickTimeSnapshot>>,
}

#[derive(Clone, Copy, Debug)]
enum Origin {
    Api,
    Console,
}

impl TickSender {
    pub fn same_handle(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// A failed send means the target handle has been retired.
    pub fn post(&self, action: Action) -> Result<(), SendError<Action>> {
        self.0
            .sender
            .send((action, Origin::Api))
            .map_err(|_| SendError(action))
    }

    pub fn post_console(&self, action: Action) -> Result<(), SendError<Action>> {
        // Canvas's walk command only targets handles currently sprinting.
        if action == Action::Walk && !self.is_sprinting() {
            return Ok(());
        }
        self.0
            .sender
            .send((action, Origin::Console))
            .map_err(|_| SendError(action))
    }

    pub fn is_frozen(&self) -> bool {
        self.0.frozen.load(Ordering::Relaxed)
    }

    pub fn is_sprinting(&self) -> bool {
        self.0.sprinting.load(Ordering::Relaxed)
    }

    /// Enable tick timestamp publication for this handle and read its latest
    /// sample. Publication starts at the next tick boundary after subscription.
    pub fn tick_times(&self) -> TickTimeSnapshot {
        *self.0.times.get_or_init(Mutex::default).lock().unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickStart {
    pub interval_ns: i64,
    /// Canvas requests one client update per nonempty batch, even for no-ops.
    pub broadcast: bool,
    /// Nanoseconds past the expected start if the warning threshold was met.
    pub overload_ns: Option<i64>,
}

#[derive(Debug)]
pub struct TickState {
    sender: TickSender,
    actions: Receiver<(Action, Origin)>,
    sprint_target: i64,
    last_end_ns: i64,
    api_paused: bool,
    console_paused: bool,
    step_ticks: u32,
    stepping: bool,
}

impl Default for TickState {
    fn default() -> Self {
        let (sender, actions) = mpsc::channel();
        Self {
            sender: TickSender(Arc::new(Control {
                sender,
                frozen: AtomicBool::new(false),
                sprinting: AtomicBool::new(false),
                times: OnceLock::new(),
            })),
            actions,
            sprint_target: UNSET,
            last_end_ns: UNSET,
            api_paused: false,
            console_paused: false,
            step_ticks: 0,
            stepping: false,
        }
    }
}

impl TickState {
    pub fn sender(&self) -> TickSender {
        self.sender.clone()
    }

    pub fn post(&self, action: Action) {
        self.sender.post(action).expect("owner holds receiver");
    }

    pub fn runs_game_elements(&self) -> bool {
        !self.api_paused && (!self.console_paused || self.stepping)
    }

    pub fn is_entity_frozen(&self, is_player: bool, player_passengers: i32) -> bool {
        !self.runs_game_elements() && !is_player && player_passengers <= 0
    }

    pub fn is_sprinting(&self) -> bool {
        self.sprint_target != UNSET
    }

    /// Call before incrementing the handle's current tick, including when paused.
    pub fn tick_start(
        &mut self,
        current_tick: i64,
        now_ns: i64,
        rate: TickRate,
        overloaded_log_millis: i64,
    ) -> TickStart {
        let was_running = self.runs_game_elements();
        let mut broadcast = false;
        let was_sprinting = self.is_sprinting();
        for (action, origin) in self.actions.try_iter() {
            match (action, origin) {
                // Resuming the console must preserve a separate API pause.
                (Action::Pause, Origin::Console) => {
                    self.console_paused = true;
                    self.step_ticks = 0;
                }
                (Action::Play, Origin::Console) => {
                    self.console_paused = false;
                    self.step_ticks = 0;
                }
                (Action::Pause, Origin::Api) => self.api_paused = true,
                (Action::Play, Origin::Api) => self.api_paused = false,
                (Action::Walk, _) => self.sprint_target = UNSET,
                (Action::Sprint(ticks), _) if ticks > 0 => {
                    self.sprint_target = current_tick.wrapping_add(ticks);
                }
                (Action::Sprint(_), _) => {}
                (Action::Step(ticks), Origin::Console) if self.console_paused => {
                    self.step_ticks = ticks;
                }
                (Action::Step(_), _) => {}
                (Action::StopStepping, Origin::Console) => self.step_ticks = 0,
                (Action::StopStepping, Origin::Api) => {}
            }
            broadcast = true;
        }

        self.stepping = self.console_paused && !self.api_paused && self.step_ticks > 0;
        if self.stepping {
            self.step_ticks -= 1;
        }
        broadcast |= was_running != self.runs_game_elements();

        // Canvas checks overload against the normal period, even in sprint.
        let expected = self.last_end_ns.wrapping_add(rate.interval_ns);
        let threshold = expected.wrapping_add(overloaded_log_millis.wrapping_mul(1_000_000));
        let overload_ns = (self.last_end_ns != UNSET && threshold <= now_ns)
            .then(|| now_ns.wrapping_sub(expected));

        // Natural expiry returns 1 ns once more on the boundary tick. A
        // queued Walk has already cleared the sprint before this check.
        let interval_ns = if self.is_sprinting() {
            if current_tick >= self.sprint_target {
                self.sprint_target = UNSET;
            }
            1
        } else {
            rate.interval_ns
        };
        if broadcast {
            self.sender
                .0
                .frozen
                .store(!self.runs_game_elements(), Ordering::Relaxed);
        }
        if was_sprinting != self.is_sprinting() {
            self.sender
                .0
                .sprinting
                .store(self.is_sprinting(), Ordering::Relaxed);
        }
        if let Some(times) = self.sender.0.times.get() {
            times.lock().unwrap().running = Some(TickTime {
                number: current_tick.wrapping_add(1),
                start_ns: now_ns,
                end_ns: None,
            });
        }
        TickStart {
            interval_ns,
            broadcast,
            overload_ns,
        }
    }

    pub fn tick_end(&mut self, now_ns: i64) {
        self.last_end_ns = now_ns;
        if let Some(times) = self.sender.0.times.get() {
            let mut times = times.lock().unwrap();
            if let Some(mut sample) = times.running.take() {
                sample.end_ns = Some(now_ns);
                times.completed = Some(sample);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_subscription_distinguishes_running_and_completed_ticks() {
        let mut state = TickState::default();
        let sender = state.sender();
        let rate = TickRate::default();
        state.tick_start(0, 100, rate, 5000);
        assert_eq!(sender.tick_times(), TickTimeSnapshot::default());
        state.tick_end(200);
        state.tick_start(1, 300, rate, 5000);
        assert_eq!(
            sender.tick_times().running,
            Some(TickTime {
                number: 2,
                start_ns: 300,
                end_ns: None
            })
        );
        state.tick_end(400);
        state.tick_start(2, 500, rate, 5000);
        let times = sender.tick_times();
        assert_eq!(times.running.unwrap().number, 3);
        assert_eq!(
            times.completed,
            Some(TickTime {
                number: 2,
                start_ns: 300,
                end_ns: Some(400)
            })
        );
        assert_eq!(
            TickWindow::ALL.map(TickWindow::seconds),
            [5, 15, 60, 300, 900]
        );
    }

    fn start(state: &mut TickState, tick: i64) -> TickStart {
        state.tick_start(tick, 0, TickRate::default(), DEFAULT_OVERLOADED_LOG_MILLIS)
    }

    #[test]
    fn startup_and_runtime_use_distinct_java_conversions() {
        assert_eq!(TickRate::default().interval_ns(), 50_000_000);
        assert_eq!(TickRate::new(10_000.0).unwrap().interval_ns(), 100_000);
        assert_eq!(
            TickRate::new(0.01).unwrap().interval_ns(),
            i64::from(i32::MAX)
        );
        assert_eq!(
            TickRate::from_config(0.01).unwrap().interval_ns(),
            100_000_006_144
        );
        for rate in [0.009, 10_001.0, f32::NAN, f32::INFINITY] {
            assert!(TickRate::new(rate).is_err());
        }
        for rate in [0.0, -1.0, f32::NAN, f32::MAX] {
            assert!(TickRate::from_config(rate).is_err());
        }
    }

    #[test]
    fn remote_actions_are_fifo_and_only_apply_on_tick_start() {
        let mut state = TickState::default();
        let sender = state.sender();
        std::thread::spawn(move || {
            for action in [Action::Pause, Action::Play, Action::Pause] {
                sender.post(action).unwrap();
            }
        })
        .join()
        .unwrap();
        assert!(state.runs_game_elements());
        assert!(start(&mut state, 0).broadcast);
        assert!(state.is_entity_frozen(false, 0));
        assert!(!state.is_entity_frozen(true, 0));
        assert!(!state.is_entity_frozen(false, 1));
        assert!(!start(&mut state, 1).broadcast);
        state.post(Action::Play);
        assert!(start(&mut state, 2).broadcast);
        assert!(!state.is_entity_frozen(false, 0));
        let sender = state.sender();
        drop(state);
        assert!(sender.post(Action::Pause).is_err());
    }

    #[test]
    fn console_steps_exactly_then_refreezes_and_preserves_an_api_pause() {
        let mut state = TickState::default();
        let control = state.sender();
        control.post_console(Action::Pause).unwrap();
        start(&mut state, 0);
        assert!(control.is_frozen());

        control.post_console(Action::Step(2)).unwrap();
        assert!(start(&mut state, 1).broadcast);
        assert!(state.runs_game_elements());
        start(&mut state, 2);
        assert!(state.runs_game_elements());
        assert!(start(&mut state, 3).broadcast);
        assert!(control.is_frozen());

        control.post_console(Action::Step(10)).unwrap();
        start(&mut state, 4);
        assert!(state.runs_game_elements());
        control.post_console(Action::StopStepping).unwrap();
        start(&mut state, 5);
        assert!(control.is_frozen());

        control.post(Action::Pause).unwrap();
        control.post_console(Action::Step(1)).unwrap();
        start(&mut state, 6);
        assert!(control.is_frozen());
        control.post_console(Action::Play).unwrap();
        start(&mut state, 7);
        assert!(control.is_frozen());
        control.post(Action::Play).unwrap();
        start(&mut state, 8);
        assert!(!control.is_frozen());
    }

    #[test]
    fn sprint_tracks_handle_ticks_even_while_paused() {
        let mut state = TickState::default();
        state.post(Action::Pause);
        state.post(Action::Sprint(2));
        assert_eq!(start(&mut state, 90).interval_ns, 1);
        state.post(Action::Sprint(0));
        assert!(start(&mut state, 91).broadcast);
        assert!(state.is_sprinting());
        assert_eq!(start(&mut state, 92).interval_ns, 1);
        assert!(!state.is_sprinting());
        assert_eq!(start(&mut state, 93).interval_ns, 50_000_000);
        assert!(!state.runs_game_elements());
    }

    #[test]
    fn walk_stops_a_sprint_immediately() {
        let mut state = TickState::default();
        state.post(Action::Sprint(100));
        state.post(Action::Walk);
        assert_eq!(start(&mut state, 0).interval_ns, 50_000_000);
        assert!(!state.is_sprinting());
    }

    #[test]
    fn overload_includes_equality_and_uses_normal_period_during_sprint() {
        let mut state = TickState::default();
        let rate = TickRate::default();
        assert_eq!(state.tick_start(0, 99_000_000, rate, 1).overload_ns, None);
        state.tick_end(100_000_000);
        state.post(Action::Sprint(5));
        assert_eq!(state.tick_start(1, 150_999_999, rate, 1).overload_ns, None);
        state.tick_end(151_000_000);
        let next = state.tick_start(2, 202_000_000, rate, 1);
        assert_eq!(next.interval_ns, 1);
        assert_eq!(next.overload_ns, Some(1_000_000));
    }
}
