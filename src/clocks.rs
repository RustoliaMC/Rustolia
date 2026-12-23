//! Global-tick-owned 26.3 clocks. The level's game time is independent of
//! pausing a clock, changing its rate, or disabling the advance_time rule.
//! Timeline lengths and markers come from the synchronization registry.

mod network;
mod saved;
mod timeline;
pub use timeline::{TimeMarker, TimelineTime, TimerMove};

use crate::commands::TimeQuery;
use crate::nbt::Compound;
use crate::registry::RegistrySnapshot;
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::sync::{
    Arc,
    atomic::{AtomicI32, Ordering},
};

pub const OVERWORLD: &str = "minecraft:overworld";
pub const THE_END: &str = "minecraft:the_end";
pub const DAY: &str = "minecraft:day";
pub(crate) const CLOCKS: &str = "minecraft:world_clock";
pub(crate) const TIMELINES: &str = "minecraft:timeline";

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason.into())
}

fn named(actual: &str, requested: &str) -> bool {
    actual == requested || actual.strip_prefix("minecraft:") == Some(requested)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockState {
    pub total_ticks: i64,
    pub partial_tick: f32,
    pub rate: f32,
    pub paused: bool,
}

impl Default for ClockState {
    fn default() -> Self {
        Self {
            total_ticks: 0,
            partial_tick: 0.,
            rate: 1.,
            paused: false,
        }
    }
}

impl ClockState {
    /// ServerClockInstance.tick uses a float accumulator and a signed int
    /// floor for each step, so combining many steps can change the result.
    pub fn tick(&mut self) {
        if self.paused {
            return;
        }
        self.partial_tick += self.rate;
        let full = self.partial_tick.floor() as i32;
        self.partial_tick -= full as f32;
        self.total_ticks = self.total_ticks.wrapping_add(i64::from(full));
    }

    pub fn network_rate(&self, advance_time: bool) -> f32 {
        if self.paused || !advance_time {
            0.
        } else {
            self.rate
        }
    }
}

#[derive(Debug, Clone)]
struct Clock {
    name: String,
    state: ClockState,
    markers: BTreeMap<String, TimeMarker>,
}

#[derive(Debug, Clone)]
struct Timeline {
    clock: usize,
    period: Option<i32>,
}

/// World ticks still increment each dimension's own game time. Only the
/// global owner advances shared clocks. Region climate reads need only the
/// current position in the day, not a lock on another world's tick thread.
#[derive(Debug, Clone)]
enum SharedClock {
    Server {
        inactive: Box<Compound>,
        day: Arc<AtomicI32>,
    },
    Follower(Arc<AtomicI32>),
}

/// Construct from the registry before starting the tick loop. Mutable methods
/// are intended to run in the global tick context, like ServerClockManager.
#[derive(Debug, Clone)]
pub struct WorldClocks {
    clocks: Vec<Clock>,
    timelines: BTreeMap<String, Timeline>,
    game_time: i64,
    advance_time: bool,
    root: Compound,
    target: Option<crate::level::saved::SavedLevel>,
    shared: Option<SharedClock>,
}

impl WorldClocks {
    /// In-memory clocks without a persistence target.
    pub fn from_registry(registry: &RegistrySnapshot) -> io::Result<Self> {
        if registry.data_version() != crate::chunk::DATA_VERSION as u32 {
            return Err(invalid("incompatible clock registry"));
        }
        let names = registry
            .entries(CLOCKS)
            .ok_or_else(|| invalid("missing world clocks"))?;
        let clocks = names
            .iter()
            .map(|name| Clock {
                name: name.clone(),
                state: ClockState::default(),
                markers: BTreeMap::new(),
            })
            .collect();
        let mut result = Self {
            clocks,
            timelines: BTreeMap::new(),
            game_time: 0,
            advance_time: true,
            root: Compound::new(),
            target: None,
            shared: None,
        };
        let overworld = result.index(OVERWORLD)?;
        result.index(THE_END)?;
        result.load_timelines(registry)?;
        if !result
            .timelines
            .get(DAY)
            .is_some_and(|day| day.clock == overworld && day.period.is_some())
        {
            return Err(invalid("missing overworld day timeline"));
        }
        Ok(result)
    }

    fn index(&self, id: &str) -> io::Result<usize> {
        self.clocks
            .iter()
            .position(|c| named(&c.name, id))
            .ok_or_else(|| invalid(format!("unknown clock {id}")))
    }

    pub fn state(&self, clock: &str) -> io::Result<ClockState> {
        Ok(self.clocks[self.index(clock)?].state)
    }

    pub fn game_time(&self) -> i64 {
        self.game_time
    }

    pub fn set_advance_time(&mut self, enabled: bool) {
        self.advance_time = enabled;
    }

    pub fn advance_time(&self) -> bool {
        self.advance_time
    }

    pub fn tick(&mut self) {
        self.game_time = self.game_time.wrapping_add(1);
        if self.advance_time && !matches!(self.shared, Some(SharedClock::Follower(_))) {
            for clock in &mut self.clocks {
                clock.state.tick();
            }
            self.publish_day();
        }
    }

    fn publish_day(&self) {
        if let Some(SharedClock::Server { day, .. }) = &self.shared {
            day.store(self.query(TimeQuery::Day), Ordering::Relaxed);
        }
    }

    pub(crate) fn follow(&mut self, primary: &Self) {
        if let Some(SharedClock::Server { day, .. }) = &primary.shared {
            self.shared = Some(SharedClock::Follower(day.clone()));
        }
    }

    pub fn set_total_ticks(&mut self, clock: &str, ticks: i64) -> io::Result<()> {
        let i = self.index(clock)?;
        self.clocks[i].state.total_ticks = ticks;
        self.clocks[i].state.partial_tick = 0.;
        self.publish_day();
        Ok(())
    }

    /// Paper clamps the result to zero and retains the existing fraction.
    pub fn add_ticks(&mut self, clock: &str, delta: i64) -> io::Result<()> {
        let i = self.index(clock)?;
        let state = &mut self.clocks[i].state;
        state.total_ticks = state.total_ticks.wrapping_add(delta).max(0);
        self.publish_day();
        Ok(())
    }

    pub fn set_paused(&mut self, clock: &str, paused: bool) -> io::Result<()> {
        let i = self.index(clock)?;
        self.clocks[i].state.paused = paused;
        Ok(())
    }

    pub fn set_rate(&mut self, clock: &str, rate: f32) -> io::Result<()> {
        if !(1.0e-5..=1000.).contains(&rate) {
            return Err(invalid("clock rate outside command range"));
        }
        self.set_plugin_rate(clock, rate)
    }

    /// CraftWorld accepts any positive finite rate, while /time limits
    /// rate arguments independently.
    pub(crate) fn set_plugin_rate(&mut self, clock: &str, rate: f32) -> io::Result<()> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(invalid("clock rate must be positive and finite"));
        }
        let i = self.index(clock)?;
        self.clocks[i].state.rate = rate;
        Ok(())
    }

    /// Return the integer command result, with TimeCommand.wrapTime semantics.
    pub fn query(&self, kind: TimeQuery) -> i32 {
        let day = &self.timelines[DAY];
        let total = self.clocks[day.clock].state.total_ticks;
        let value = match kind {
            TimeQuery::GameTime => self.game_time,
            TimeQuery::Time => total,
            TimeQuery::Day => match &self.shared {
                Some(SharedClock::Follower(day)) => return day.load(Ordering::Relaxed),
                _ => day.time(total).current_ticks,
            },
            TimeQuery::DayRepetition => i64::from(day.time(total).period_count),
        };
        (value % i64::from(i32::MAX)) as i32
    }

    /// Numeric /time set uses an absolute tick count. The command reports
    /// an unchanged target as an error without resetting any partial tick.
    pub fn set_time(&mut self, ticks: i32) -> io::Result<()> {
        if ticks < 0 {
            return Err(invalid("negative time"));
        }
        if self.state(OVERWORLD)?.total_ticks == i64::from(ticks) {
            return Err(invalid("clock is already at that time"));
        }
        self.set_total_ticks(OVERWORLD, i64::from(ticks))
    }

    /// Paper's time-skip command resolves the next occurrence even when the
    /// current tick coincides with a periodic marker. No event is synthesized.
    pub fn set_time_marker(&mut self, marker: &str) -> io::Result<()> {
        let timer = self.resolve_timer_move(OVERWORLD, marker)?;
        if timer.current_time == timer.target_time {
            return Err(invalid("already at time marker"));
        }
        self.set_total_ticks(OVERWORLD, timer.target_time)
    }
}
