//! Mutate the world's clocks on the global owner. Connection threads read
//! short snapshots, then release the clock lock before any network I/O.
pub mod boss;
mod console;
pub(super) use console::run_cart_commands;
mod difficulty;
mod scoreboard;
mod sleep;
mod stopwatch;
mod weather;
pub use weather::{WeatherCause, WeatherEvents};

use super::*;
use crate::clocks::{OVERWORLD, WorldClocks};
use crate::commands::{ClockAction, Command, TimeQuery};
use crate::gamerules::{GameRules, Rule, SavedRules, Value};
use crate::level::BuiltinDimension;
use crate::properties::Difficulty;
use crate::random::LegacyRandomSource;
use crate::scheduler::TickWorld;
use crate::stopwatches::Stopwatches;
use crate::weather::{SavedWeather, WeatherLevels};
pub(super) use scoreboard::display::component as literal_component;
pub(super) use scoreboard::display::{
    DisplayObjective, DisplayScore, ScoreChange, ScoreCursor, ScoreFormat, ScoreUpdate,
};
pub(super) use scoreboard::{edit, teams};
use std::sync::{Weak, mpsc};
use std::time::{Duration, Instant};

// AbstractCommandExecution flattens a syntax exception before sendFailure
// wraps it in an empty red component, even for translatable errors.
pub(super) fn global_failure(message: String) -> crate::nbt::Tag {
    use crate::nbt::{Compound, Tag};
    let mut parent = Compound::new();
    parent.insert("text", Tag::String("".into()));
    parent.insert("color", Tag::String("red".into()));
    parent.insert("extra", Tag::List(vec![Tag::String(message.into())]));
    Tag::Compound(parent)
}

struct State {
    primary: bool,
    clocks: WorldClocks,
    difficulty: difficulty::Changes,
    bosses: Arc<boss::BossEvents>,
    scoreboard: scoreboard::Board,
    stopwatches: Stopwatches,
    started: Instant,
    rules: SavedRules,
    weather: SavedWeather,
    sleep: sleep::Sleep,
    sleeping: crate::config::Sleeping,
    weather_rng: LegacyRandomSource,
    events: Option<TimeEvents>,
    tick: i64,
    revision: u64,
}

#[derive(Default)]
struct TimeEvents {
    rules: Option<GameRuleEvents>,
    weather: Option<(BuiltinDimension, WeatherEvents)>,
}

impl State {
    fn now_ms(&self) -> i64 {
        self.started.elapsed().as_millis() as i64
    }

    fn tick(&mut self, number: i64, runs_game_elements: bool) -> Option<sleep::NightSkip> {
        self.tick = number;
        if runs_game_elements {
            self.clocks.tick();
            // ServerLevel.advanceWeatherCycle leaves a dry dimension's
            // saved weather counters untouched, even after /weather.
            if !self.weather.dry_dimension {
                let previous = self.weather.clock;
                self.weather
                    .clock
                    .tick(self.rules.values.advance_weather, &mut self.weather_rng);
                if let Some((rain, thunder)) = self.stage_weather(previous) {
                    return Some(sleep::NightSkip::Weather { rain, thunder });
                }
            }
            return self.tick_sleep();
        }
        None
    }
}

/// A sleep vote proposes a signed change from the current Overworld clock
/// on the global owner. Return the adjusted skip amount or None to cancel.
pub type ClockTimeSkipEvents = Arc<dyn Fn(i64, i64) -> Option<i64> + Send + Sync>;

/// The sender is absent for console and plugin API changes. Return None to veto,
/// or a value of the same type and within the registry bounds.
pub type GameRuleEvents = Arc<dyn Fn(Option<i32>, Rule, Value) -> Option<Value> + Send + Sync>;

/// The global owner reports the player (None for console), old difficulty
/// and requested difficulty to WorldDifficultyChangeEvent before applying it.
pub type DifficultyEvents =
    Arc<dyn Fn(BuiltinDimension, Option<i32>, Difficulty, Difficulty) + Send + Sync>;

/// Weak access to a running world's rules. Reads use a snapshot. Writes
/// can only run in a global task or a game-rule event for this same world.
#[derive(Clone)]
pub struct GameRuleAccess {
    dimension: BuiltinDimension,
    live: Weak<TickWorld>,
    state: Weak<Mutex<State>>,
    difficulty: Weak<crate::difficulty::SavedDifficulty>,
    difficulty_events: Option<DifficultyEvents>,
}

impl GameRuleAccess {
    pub fn game_time(&self) -> Option<i64> {
        Some(self.state.upgrade()?.lock().ok()?.clocks.game_time())
    }

    pub fn clock(&self, name: &str) -> Option<crate::clocks::ClockState> {
        self.state.upgrade()?.lock().ok()?.clocks.state(name).ok()
    }

    fn edit_clock(&self, edit: impl FnOnce(&mut WorldClocks) -> io::Result<()>) -> io::Result<()> {
        let owner = self.live.upgrade().ok_or_else(|| invalid("World closed"))?;
        crate::scheduler::TickGuard::ensure_global(
            &owner,
            "Clock changes require the global owner",
        )
        .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))?;
        if owner.is_stopped() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Clock changes require the global owner",
            ));
        }
        let state = self
            .state
            .upgrade()
            .ok_or_else(|| invalid("Clock store closed"))?;
        let mut state = state.lock().unwrap();
        edit(&mut state.clocks)?;
        state.revision = state.revision.wrapping_add(1);
        Ok(())
    }

    /// Compute the edited target using the original ClockTimeSkipEvent
    /// snapshot, even when its listeners changed the clock recursively.
    pub fn skip_clock(&self, name: &str, before: i64, amount: i64) -> io::Result<()> {
        self.edit_clock(|clocks| clocks.set_total_ticks(name, before.wrapping_add(amount).max(0)))
    }

    pub fn set_clock_paused(&self, name: &str, paused: bool) -> io::Result<()> {
        self.edit_clock(|clocks| clocks.set_paused(name, paused))
    }

    pub fn set_clock_rate(&self, name: &str, rate: f32) -> io::Result<()> {
        self.edit_clock(|clocks| clocks.set_plugin_rate(name, rate))
    }

    pub(crate) fn set_hardcore(&self, enabled: bool) -> io::Result<()> {
        let owner = self.live.upgrade().ok_or_else(|| invalid("World closed"))?;
        crate::scheduler::TickGuard::ensure_global(&owner, "Hardcore changes require the global owner")
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))?;
        self.difficulty.upgrade().ok_or_else(|| invalid("Difficulty store closed"))?
            .set_hardcore(enabled);
        Ok(())
    }

    pub fn difficulty(&self) -> Option<Difficulty> {
        if self.live.upgrade()?.is_stopped() {
            return None;
        }
        Some(self.difficulty.upgrade()?.get().0)
    }

    pub fn read(&self) -> Option<GameRules> {
        if self.live.upgrade()?.is_stopped() {
            return None;
        }
        Some(self.state.upgrade()?.lock().ok()?.rules.values)
    }

    pub fn set(&self, rule: Rule, value: Value) -> io::Result<bool> {
        if !self
            .live
            .upgrade()
            .is_some_and(|live| live.owns_global() && !live.is_stopped())
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Game rule changes require the global owner",
            ));
        }
        let live = Time(
            self.state
                .upgrade()
                .ok_or_else(|| invalid("Game rule store closed"))?,
        );
        live.update(None, rule, value)
    }
}

#[derive(Clone)]
pub(super) struct Time(Arc<Mutex<State>>);

#[derive(Default)]
pub(super) struct Cursor {
    interval: i64,
    revision: Option<u64>,
    local_revision: u64,
    pub manager: Option<Time>,
    personal_clock: Option<(&'static str, i64, bool)>,
    weather: WeatherLevels,
    difficulty_revision: u64,
    sleep_revision: u64,
    pub sleep_changed: bool,
    pub sleep_ticks: i32,
    pub check_deep: bool,
    pub spectator: Option<bool>,
    pub difficulty: Vec<(Difficulty, bool)>,
}

impl Cursor {
    pub fn select_clock(&mut self, clock: Option<(&'static str, i64, bool)>, resync: bool) {
        if resync || self.personal_clock != clock {
            self.revision = None;
        }
        self.personal_clock = clock;
    }

    fn full_sync(&self, clocks: &WorldClocks) -> Vec<u8> {
        if let Some((key, offset, relative)) = self.personal_clock {
            // WorldClocks::open requires both built-in clock keys.
            return clocks.full_sync_for(key, offset, relative).unwrap();
        }
        clocks.full_sync()
    }
}

impl Time {
    pub(super) fn bosses(&self) -> Arc<boss::BossEvents> {
        self.0.lock().unwrap().bosses.clone()
    }

    pub(super) fn configure_sleep(
        &self,
        settings: crate::config::Sleeping,
        events: Option<ClockTimeSkipEvents>,
    ) {
        let mut state = self.0.lock().unwrap();
        state.sleeping = settings;
        state.sleep.events = events;
    }

    pub fn start(
        root: &Path,
        registry: &RegistrySnapshot,
        world: &World,
        events: Option<GameRuleEvents>,
    ) -> io::Result<Self> {
        let mut clocks = WorldClocks::open_disposable(root, registry)?;
        if world.shared_time {
            clocks.use_server_clock()?;
        }
        let rules = SavedRules::open_with_clock(root, clocks.advance_time())?;
        let weather = SavedWeather::open_disposable(root, world.initial_weather())?;
        let scoreboard = scoreboard::Board::open_with_registry(root, registry.statistics())?;
        let stopwatches = Stopwatches::open_disposable(root, 0)?;
        clocks.set_advance_time(rules.values.advance_time);
        Self::running(
            world,
            State {
                primary: true,
                clocks,
                difficulty: Default::default(),
                bosses: Arc::new(boss::BossEvents::open_disposable(root)?),
                scoreboard,
                stopwatches,
                started: Instant::now(),
                rules,
                weather,
                sleep: Default::default(),
                sleeping: Default::default(),
                weather_rng: Self::weather_rng()?,
                events: events.map(|rules| TimeEvents {
                    rules: Some(rules),
                    weather: None,
                }),
                tick: 0,
                revision: 0,
            },
        )
    }

    fn weather_rng() -> io::Result<LegacyRandomSource> {
        let seed =
            getrandom::u64().map_err(|_| io::Error::other("weather randomness unavailable"))?;
        Ok(LegacyRandomSource::new(seed as i64))
    }

    /// ServerLevel creates its own GameRules, WeatherData and clock manager.
    /// Secondary levels never load or publish a second server scoreboard,
    /// stopwatch store, or set of boss events.
    pub(super) fn mount(
        &self,
        root: &Path,
        registry: &RegistrySnapshot,
        world: &World,
        settings: &PlaySettings,
    ) -> io::Result<Self> {
        let id = world.dimension();
        debug_assert_ne!(world.dimension_key(), BuiltinDimension::Overworld.id());
        let mut clocks = WorldClocks::open_level(root, registry, id)?;
        if world.shared_time {
            clocks.follow(&self.0.lock().unwrap().clocks);
        }
        let rules = SavedRules::open_level(root, clocks.advance_time(), id)?;
        clocks.set_advance_time(rules.values.advance_time);
        let weather = SavedWeather::open_level(root, world.initial_weather(), id)?;
        let time = Self::running(
            world,
            State {
                primary: false,
                clocks,
                difficulty: Default::default(),
                bosses: self.bosses(),
                scoreboard: Default::default(),
                stopwatches: Stopwatches::inactive(),
                started: Instant::now(),
                rules,
                weather,
                sleep: Default::default(),
                sleeping: settings.sleeping.clone(),
                weather_rng: Self::weather_rng()?,
                events: settings.rule_events(id).map(|rules| TimeEvents {
                    rules: Some(rules),
                    weather: None,
                }),
                tick: 0,
                revision: 0,
            },
        )?;
        time.configure_weather(id, settings.weather_events.clone());
        time.configure_sleep(
            settings.sleeping.clone(),
            settings.clock_time_skip_events.clone(),
        );
        Ok(time)
    }

    fn running(world: &World, state: State) -> io::Result<Self> {
        let time = Self(Arc::new(Mutex::new(state)));
        let live = time.clone();
        world
            .live
            .schedule_global(1, Some(1), move |_, tick| {
                live.tick_global(tick.number, tick.runs_game_elements);
            })
            .map_err(io::Error::other)?;
        Ok(time)
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_selected(None)
    }

    pub(super) fn save_selected(
        &self,
        options: Option<&crate::config::Autosave>,
    ) -> io::Result<()> {
        // Capture all values on the same global tick. Never keep the
        // global owner waiting while the snapshots are written.
        let (rules, clocks, weather, stopwatches, scoreboard, bosses) = {
            let state = self.0.lock().unwrap();
            let primary = state.primary && state.clocks.dimension() == BuiltinDimension::Overworld;
            (
                options
                    .is_none_or(|o| o.autosave_gamerules)
                    .then(|| state.rules.clone()),
                options
                    .is_none_or(|o| o.autosave_time)
                    .then(|| state.clocks.clone()),
                options
                    .is_none_or(|o| o.autosave_weather)
                    .then(|| state.weather.clone()),
                (primary && options.is_none_or(|o| o.autosave_stopwatches))
                    .then(|| state.stopwatches.snapshot(state.now_ms()))
                    .flatten(),
                (primary && options.is_none_or(|o| o.autosave_scoreboards))
                    .then(|| state.scoreboard.snapshot())
                    .flatten(),
                (primary && options.is_none_or(|o| o.autosave_custom_boss_events))
                    .then(|| state.bosses.clone()),
            )
        };
        rules
            .as_ref()
            .map_or(Ok(()), SavedRules::save)
            .and(clocks.as_ref().map_or(Ok(()), WorldClocks::save))
            .and(weather.as_ref().map_or(Ok(()), SavedWeather::save))
            .and(stopwatches.map_or(Ok(()), |snapshot| {
                snapshot.save()?;
                self.0.lock().unwrap().stopwatches.saved(&snapshot);
                Ok(())
            }))
            .and(scoreboard.map_or(Ok(()), |snapshot| {
                let root = snapshot.save()?;
                self.0.lock().unwrap().scoreboard.saved(&snapshot, root);
                Ok(())
            }))
            .and(bosses.map_or(Ok(()), |events| events.save()))
    }

    pub fn access(&self, world: &World) -> GameRuleAccess {
        GameRuleAccess {
            dimension: world.dimension(),
            live: Arc::downgrade(&world.live),
            state: Arc::downgrade(&self.0),
            difficulty: world
                .difficulty
                .as_ref()
                .map(Arc::downgrade)
                .unwrap_or_default(),
            difficulty_events: world.difficulty_events.clone(),
        }
    }

    pub fn rules(&self) -> GameRules {
        self.0.lock().unwrap().rules.values
    }

    // Repeated visits to the marker (for example, with daylight paused)
    // each roll the siege. Skipping over the marker does not roll it.
    pub(super) fn siege_clock(&self) -> (GameRules, u8, bool) {
        let state = self.0.lock().unwrap();
        let rules = state.rules.values;
        let day = state.clocks.query(TimeQuery::Day);
        let levels = state.weather.clock.levels;
        let dark = crate::mobs::sky_darkening(day, levels.rain, levels.thunder);
        let roll = dark >= 4
            && rules.spawn_mobs
            && rules.spawn_monsters
            && state
                .clocks
                .marker(OVERWORLD, "roll_village_siege")
                .is_ok_and(|marker| marker.occurs_at(i64::from(day)));
        (rules, if levels.is_thundering() { 10 } else { dark }, roll)
    }

    /// One clock read for the entire region's living-entity tick.
    pub(super) fn climate(&self) -> (i32, WeatherLevels) {
        let state = self.0.lock().unwrap();
        (
            state.clocks.query(TimeQuery::Day),
            state.weather.clock.levels,
        )
    }

    // Read the local state before a shared clock. Never hold both locks
    // while a mounted world can call back into the server owner.
    fn manager<'a>(
        local: std::sync::MutexGuard<'a, State>,
        source: Option<&'a Time>,
    ) -> std::sync::MutexGuard<'a, State> {
        if let Some(server) = source {
            drop(local);
            server.0.lock().unwrap()
        } else {
            local
        }
    }

    /// The border uses local game time even with a shared clock packet.
    pub fn level_sync(&self, cursor: &mut Cursor, id: i32) -> (i64, Vec<u8>, WeatherLevels) {
        let state = self.0.lock().unwrap();
        let game_time = state.clocks.game_time();
        cursor.local_revision = state.revision;
        cursor.weather = state.weather.clock.levels;
        let state = Self::manager(state, cursor.manager.as_ref());
        cursor.interval = state.tick.wrapping_add(i64::from(id)).div_euclid(20);
        cursor.revision = Some(state.revision);
        (game_time, cursor.full_sync(&state.clocks), cursor.weather)
    }

    /// Send full clock values on join or edits, and stagger the twenty-tick
    /// game time updates by entity ID. Coalesce intervals missed during I/O.
    /// Weather deltas follow the last values delivered to this connection.
    pub fn poll(
        &self,
        cursor: &mut Cursor,
        id: i32,
    ) -> (Option<Vec<u8>>, impl Iterator<Item = [u8; 5]> + use<>) {
        let state = self.0.lock().unwrap();
        state.sleep.snapshot(cursor, id);
        let levels = state.weather.clock.levels;
        let changes = levels.changes_since(cursor.weather);
        cursor.weather = levels;
        // A local advance_time edit sends a full update here even if
        // the shared clock's actual rate is governed by the Overworld.
        let local_update = cursor.local_revision != state.revision;
        cursor.local_revision = state.revision;
        let state = Self::manager(state, cursor.manager.as_ref());
        let interval = state.tick.wrapping_add(i64::from(id)).div_euclid(20);
        let updated = local_update || cursor.revision != Some(state.revision);
        if !updated && cursor.interval == interval {
            return (None, changes);
        }
        cursor.interval = interval;
        cursor.revision = Some(state.revision);
        let time = if updated {
            cursor.full_sync(&state.clocks)
        } else {
            state.clocks.game_time_sync()
        };
        (Some(time), changes)
    }

    pub fn query(&self, query: TimeQuery) -> i32 {
        self.0.lock().unwrap().clocks.query(query)
    }

    /// The displayed count uses the original long. Only the command's
    /// integer return value is reduced modulo Integer.MAX_VALUE.
    pub(super) fn query_clock(&self, clock: &str, query: TimeQuery) -> io::Result<i64> {
        let state = self.0.lock().unwrap();
        match query {
            TimeQuery::Time => Ok(state.clocks.state(clock)?.total_ticks),
            TimeQuery::GameTime => Ok(state.clocks.game_time()),
            _ if clock != OVERWORLD => Err(io::Error::other(format!(
                "Timeline minecraft:day is not valid for clock {clock}"
            ))),
            TimeQuery::Day => Ok(state.clocks.timeline(crate::clocks::DAY)?.current_ticks),
            TimeQuery::DayRepetition => Ok(i64::from(
                state.clocks.timeline(crate::clocks::DAY)?.period_count,
            )),
        }
    }

    /// Includes global ticks where the per-dimension game clock was paused.
    pub(super) fn global_tick(&self) -> i64 {
        self.0.lock().unwrap().tick
    }

    pub(super) fn game_time(&self) -> i64 {
        self.0.lock().unwrap().clocks.game_time()
    }

    fn clock_action(command: Command) -> (Option<String>, ClockAction) {
        let action = match command {
            Command::Clock { clock, action } => return (clock, action),
            Command::TimeSet(ticks) => ClockAction::Set(ticks),
            Command::TimeMarker(marker) => ClockAction::SetMarker(marker.into()),
            Command::TimeQuery(TimeQuery::Time) => ClockAction::QueryTime,
            Command::TimeQuery(kind @ (TimeQuery::Day | TimeQuery::DayRepetition)) => {
                ClockAction::QueryTimeline {
                    id: crate::clocks::DAY.into(),
                    repetition: kind == TimeQuery::DayRepetition,
                }
            }
            _ => unreachable!(),
        };
        (None, action)
    }

    pub(super) fn clock_command(
        &self,
        owner: &World,
        dimension: BuiltinDimension,
        command: Command,
    ) -> io::Result<(String, i32, bool)> {
        let (clock, action) = Self::clock_action(command);
        let clock = clock
            .or_else(|| dimension.default_clock().map(str::to_owned))
            .ok_or_else(|| {
                io::Error::other(format!(
                    "There is no default clock in dimension {}",
                    dimension.id()
                ))
            })?;
        let wrap = |ticks: i64| (ticks % i64::from(i32::MAX)) as i32;
        match action {
            ClockAction::QueryTime | ClockAction::QueryTimeline { .. } => {
                let ticks = self.on_global(owner, move |time| {
                    let state = time.0.lock().unwrap();
                    match &action {
                        ClockAction::QueryTimeline { id, repetition } => {
                            let value = state.clocks.clock_timeline(&clock, id)?;
                            Ok(if *repetition {
                                i64::from(value.period_count)
                            } else {
                                value.current_ticks
                            })
                        }
                        _ => Ok(state.clocks.state(&clock)?.total_ticks),
                    }
                })?;
                Ok((format!("The time is {ticks}"), wrap(ticks), false))
            }
            ClockAction::Pause(paused) => {
                self.edit_clock(owner, clock.clone(), action)?;
                let status = if paused { "Paused" } else { "Resumed" };
                Ok((format!("{status} clock {clock}"), 1, true))
            }
            ClockAction::Rate(rate) => {
                self.edit_clock(owner, clock.clone(), action)?;
                Ok((format!("Set clock {clock} rate to {rate}"), 1, true))
            }
            _ => {
                let ticks = self.edit_clock(owner, clock, action)?;
                Ok((format!("Set the time to {ticks}"), wrap(ticks), true))
            }
        }
    }

    fn edit_clock(&self, world: &World, clock: String, action: ClockAction) -> io::Result<i64> {
        self.on_global(world, move |time| {
            let mut state = time.0.lock().unwrap();
            let current = state.clocks.state(&clock)?;
            match &action {
                ClockAction::Set(ticks) => {
                    let target = i64::from(*ticks).max(0);
                    if current.total_ticks == target {
                        return Err(io::Error::other(format!(
                            "Clock {clock} is already set to {target} tick(s)"
                        )));
                    }
                    state.clocks.set_total_ticks(&clock, target)?;
                }
                ClockAction::SetMarker(marker) => {
                    let next = state.clocks.resolve_timer_move(&clock, marker)?;
                    if next.target_time == next.current_time {
                        return Err(io::Error::other(format!(
                            "Clock {clock} is already at time marker {marker}"
                        )));
                    }
                    state.clocks.set_total_ticks(&clock, next.target_time)?;
                }
                ClockAction::Add(delta) => state.clocks.add_ticks(&clock, i64::from(*delta))?,
                ClockAction::Pause(paused) => {
                    if current.paused == *paused {
                        let status = if *paused { "paused" } else { "running" };
                        return Err(io::Error::other(format!(
                            "Clock {clock} is already {status}"
                        )));
                    }
                    state.clocks.set_paused(&clock, *paused)?;
                }
                ClockAction::Rate(rate) => {
                    if current.rate == *rate {
                        return Err(io::Error::other(format!(
                            "Clock {clock} already has rate {rate}"
                        )));
                    }
                    state.clocks.set_rate(&clock, *rate)?;
                }
                _ => unreachable!(),
            }
            state.revision = state.revision.wrapping_add(1);
            Ok(state.clocks.state(&clock)?.total_ticks)
        })
    }

    /// Canvas routes both GameRuleCommand reads and updates to the global
    /// owner. Return the prior values for query and unchanged-value feedback.
    pub fn edit_rules(
        &self,
        world: &World,
        sender: i32,
        changes: Vec<(Rule, Value)>,
        command: bool,
    ) -> io::Result<GameRules> {
        self.on_global(world, move |time| {
            let previous = time.rules();
            for &(rule, value) in &changes {
                // GameRuleCommand rejects an unchanged value before firing
                // an event. The settings UI and plugin API do not.
                if !command || value != previous.get(rule) {
                    time.update(Some(sender), rule, value)?;
                }
            }
            Ok(previous)
        })
    }

    fn update(&self, sender: Option<i32>, rule: Rule, value: Value) -> io::Result<bool> {
        if !rule.accepts(value) {
            return Err(invalid("Invalid game rule value"));
        }
        // A listener may read the current value or change another rule.
        // Never hold the world clock mutex across plugin code or overwrite
        // another edit with an old snapshot after returning from it.
        let events = self
            .0
            .lock()
            .unwrap()
            .events
            .as_ref()
            .and_then(|events| events.rules.clone());
        let accepted = match events {
            None => value,
            Some(handler) => match handler(sender, rule, value) {
                Some(value) => value,
                None => return Ok(false),
            },
        };
        let mut state = self.0.lock().unwrap();
        state
            .rules
            .values
            .set(rule, accepted)
            .map_err(io::Error::other)?;
        if let (Rule::AdvanceTime, Value::Bool(enabled)) = (rule, accepted) {
            state.clocks.set_advance_time(enabled);
            state.revision = state.revision.wrapping_add(1);
        }
        Ok(true)
    }

    pub(super) fn on_global<T: Send + 'static>(
        &self,
        world: &World,
        mut action: impl FnMut(&Time) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let (sender, receiver) = mpsc::channel();
        let live = self.clone();
        let handle = world
            .live
            .schedule_global(1, None, move |_, _| {
                let result = action(&live);
                let _ = sender.send(result);
            })
            .map_err(io::Error::other)?;
        receiver
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| {
                handle.cancel();
                io::Error::other(error)
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn test_time() -> Time {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("rustolia.flat"),
            b"Rustolia disposable flat world v1\n",
        )
        .unwrap();
        Time(Arc::new(Mutex::new(State {
            primary: true,
            clocks: WorldClocks::from_registry(&registry).unwrap(),
            difficulty: Default::default(),
            bosses: Arc::new(boss::BossEvents::open_disposable(root.path()).unwrap()),
            scoreboard: scoreboard::Board::open(root.path()).unwrap(),
            stopwatches: Stopwatches::open_disposable(root.path(), 0).unwrap(),
            started: Instant::now(),
            rules: SavedRules::default(),
            weather: SavedWeather::default(),
            sleep: Default::default(),
            sleeping: Default::default(),
            weather_rng: LegacyRandomSource::new(49),
            events: None,
            tick: 0,
            revision: 0,
        })))
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn weather_poll_follows_each_client_and_resets_on_full_level_sync() {
        let time = test_time();
        {
            let mut state = time.0.lock().unwrap();
            let data = &mut state.weather.clock.data;
            data.rain_time = 1;
            data.thunder_time = 1;
        }
        let mut first = Cursor::default();
        let mut second = Cursor::default();
        for cursor in [&mut first, &mut second] {
            assert_eq!(time.level_sync(cursor, 7).2, WeatherLevels::default());
        }
        let poll = |cursor: &mut Cursor| {
            let (clock, weather) = time.poll(cursor, 7);
            (
                clock.is_some(),
                weather.map(|body| body[0]).collect::<Vec<_>>(),
            )
        };
        time.0.lock().unwrap().tick(1, true);
        assert_eq!(poll(&mut first), (false, vec![7, 8]));
        assert_eq!(poll(&mut first), (false, vec![]));
        time.update(None, Rule::AdvanceWeather, Value::Bool(false))
            .unwrap();
        {
            let mut state = time.0.lock().unwrap();
            state.tick(2, false);
            assert_eq!(state.clocks.game_time(), 1);
            assert_eq!(state.weather.clock.levels, first.weather);
            for number in 3..=21 {
                state.tick(number, true);
            }
            assert_eq!(state.weather.clock.data.rain_time, 0);
        }
        for cursor in [&mut first, &mut second] {
            assert_eq!(poll(cursor), (true, vec![2, 7, 8]));
            assert_eq!(poll(cursor), (false, vec![]));
        }
        time.0.lock().unwrap().tick(22, true);
        let (game_time, _, weather) = time.level_sync(&mut first, 7);
        assert_eq!(game_time, 21);
        assert!(weather.is_raining());
        assert_eq!(poll(&mut first), (false, vec![]));
        assert_eq!(poll(&mut second), (false, vec![7, 8]));
    }
}
