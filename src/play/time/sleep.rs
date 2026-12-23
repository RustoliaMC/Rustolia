//! The global clock owns the sleep vote. Sessions consume a wake request
//! on their next poll, without doing network or block work under its lock.
use super::{ClockTimeSkipEvents, State, Time, TimeQuery};
use crate::clocks::{OVERWORLD, TimerMove};
use crate::config::Sleeping;
use std::collections::HashMap;

#[cfg(test)]
mod comparison;

// Each step leaves the locked state before it can call plugin code.
pub(super) enum NightSkip {
    Weather { rain: bool, thunder: bool },
    Clock(ClockTimeSkipEvents, TimerMove),
    ResetWeather,
}

struct Member {
    spectator: bool,
    ignored: bool,
    // Preserve the counter if PlayerBedLeaveEvent vetoes a natural wake.
    wake: Option<i32>,
    check_deep: bool,
    seen: u64,
}

#[derive(Default)]
pub(super) struct Sleep {
    players: HashMap<i32, Member>,
    timers: HashMap<i32, i32>,
    active: i32,
    revision: u64,
    announcement: Option<(i32, i32)>,
    pub(super) events: Option<ClockTimeSkipEvents>,
}

impl Sleep {
    // Piggyback on the connection's regular clock snapshot. A player
    // who is awake needs no extra clock locks on an unchanged poll.
    pub(super) fn snapshot(&self, cursor: &mut super::Cursor, id: i32) {
        cursor.sleep_changed |= cursor.sleep_revision != self.revision;
        cursor.sleep_revision = self.revision;
        let member = self.players.get(&id);
        cursor.sleep_ticks = self
            .timers
            .get(&id)
            .copied()
            .or_else(|| member.and_then(|p| p.wake))
            .unwrap_or_default();
        cursor.check_deep = cursor.sleep_ticks == 100 && member.is_some_and(|p| p.check_deep);
    }

    fn needed(&self, percentage: i32) -> i32 {
        // SleepStatus multiplies as Java int before dividing as float.
        let count = self.active.wrapping_mul(percentage) as f32 / 100.0;
        (count.ceil() as i32).max(1)
    }

    // SleepStatus.update announces only when a count changed and at least
    // one player is still asleep. Spectators receive the overlay too.
    fn changed(&mut self, percentage: i32) {
        self.revision = self.revision.wrapping_add(1);
        self.announcement = (!self.timers.is_empty() && percentage <= 100).then(|| {
            let votes = self.players.iter().filter(|(id, member)| {
                !member.spectator && (member.ignored || self.timers.contains_key(*id))
            }).count();
            (votes as i32, self.needed(percentage))
        });
    }

    fn wake_all(&mut self) {
        for (id, ticks) in self.timers.drain() {
            self.players.get_mut(&id).unwrap().wake = Some(ticks);
        }
        self.announcement = None;
    }
}

impl State {
    // Overworld BedRule.WHEN_DARK uses the same weather-adjusted sky
    // brightness threshold as Level.isDarkOutside, including daytime storms.
    pub(super) fn dark_outside(&self) -> bool {
        let levels = self.weather.clock.levels;
        crate::mobs::sky_darkening(
            self.clocks.query(TimeQuery::Day),
            levels.rain,
            levels.thunder,
        ) >= 4
    }

    pub(super) fn tick_sleep(&mut self) -> Option<NightSkip> {
        if self.sleep.timers.is_empty() {
            return None;
        }
        if !self.dark_outside() {
            // Player.tick also wakes a sleeper when the bed rule ceases
            // to allow sleep, even when the vote has never passed.
            self.sleep.wake_all();
            return None;
        }
        let rules = self.rules.values;
        // Faux sleepers contribute a vote, but cannot advance the night by themselves.
        let mut any_deep = false;
        let mut deep = self.sleep.players.values().filter(|m| !m.spectator && m.ignored).count() as i32;
        for (id, ticks) in &mut self.sleep.timers {
            *ticks = (*ticks + 1).min(100);
            // The clock never waits for an owner. A pending decision cannot
            // count as deep sleep even if the connection is slow to poll.
            let member = &self.sleep.players[id];
            if *ticks == 100 && !member.check_deep {
                any_deep = true;
                deep += i32::from(!member.ignored);
            }
        }
        if !any_deep || deep < self.sleep.needed(rules.players_sleeping_percentage) {
            return None;
        }
        // ServerLevel.tickSleep resolves the next occurrence, even if the
        // clock is currently at the wake marker. A missing marker or a
        // disabled time cycle does not prevent wakeup or a weather reset.
        if rules.advance_time {
            if let Some(events) = &self.sleep.events {
                if let Ok(timer) = self
                    .clocks
                    .resolve_timer_move(OVERWORLD, "wake_up_from_sleep")
                {
                    return Some(NightSkip::Clock(events.clone(), timer));
                }
            } else if self.clocks.set_time_marker("wake_up_from_sleep").is_ok() {
                self.revision = self.revision.wrapping_add(1);
            }
        }
        self.finish_sleep(true)
    }

    // Cancellation leaves the sleepers voting on subsequent ticks, but
    // ServerLevel.tickSleep still evaluates weather after the event.
    fn finish_sleep(&mut self, wake: bool) -> Option<NightSkip> {
        if wake {
            self.sleep.wake_all();
        }
        if self.rules.values.advance_weather
            && self.weather.clock.levels.is_raining()
            && self
                .events
                .as_ref()
                .is_some_and(|events| events.weather.is_some())
        {
            return Some(NightSkip::ResetWeather);
        }
        self.weather.clock.sleep(
            self.rules.values.advance_weather,
            self.sleeping.rain_stops_after_sleep,
            self.sleeping.thunder_stops_after_sleep,
        );
        None
    }
}

impl Time {
    pub(super) fn tick_global(&self, number: i64, runs_game_elements: bool) {
        let mut pending = self.0.lock().unwrap().tick(number, runs_game_elements);
        while let Some(step) = pending {
            pending = match step {
                NightSkip::Weather { rain, thunder } => self.finish_weather_tick(rain, thunder),
                NightSkip::Clock(events, timer) => {
                    let amount = events(
                        timer.current_time,
                        timer.target_time.wrapping_sub(timer.current_time),
                    );
                    let mut state = self.0.lock().unwrap();
                    if let Some(amount) = amount {
                        // The original timer survives a recursive plugin time change.
                        state
                            .clocks
                            .set_total_ticks(OVERWORLD, timer.current_time.wrapping_add(amount))
                            .expect("resolved Overworld clock");
                        state.revision = state.revision.wrapping_add(1);
                    }
                    state.finish_sleep(amount.is_some())
                }
                NightSkip::ResetWeather => {
                    self.reset_weather_for_sleep();
                    None
                }
            };
        }
    }

    pub(in crate::play) fn is_dark_outside(&self) -> bool {
        self.0.lock().unwrap().dark_outside()
    }

    pub(in crate::play) fn sleep_settings(&self) -> Sleeping {
        self.0.lock().unwrap().sleeping.clone()
    }

    /// Also called on a game mode change. Repeat reports leave the sleep
    /// counter, the player's pending wakeup and the overlay cursor intact.
    pub(in crate::play) fn sleep_join(&self, id: i32, spectator: bool) {
        let mut state = self.0.lock().unwrap();
        let percentage = state.rules.values.players_sleeping_percentage;
        let sleep = &mut state.sleep;
        let member = sleep.players.entry(id).or_insert(Member {
            spectator: true,
            ignored: false,
            wake: None,
            check_deep: false,
            seen: sleep.revision,
        });
        if member.spectator == spectator {
            return;
        }
        member.spectator = spectator;
        if spectator {
            sleep.active -= 1;
            if let Some(ticks) = sleep.timers.remove(&id) {
                member.wake = Some(ticks);
            }
        } else {
            sleep.active += 1;
        }
        sleep.changed(percentage);
    }

    pub(in crate::play) fn sleep_ignored(&self, id: i32, ignored: bool) {
        let mut state = self.0.lock().unwrap();
        let percentage = state.rules.values.players_sleeping_percentage;
        if let Some(member) = state.sleep.players.get_mut(&id)
            && member.ignored != ignored
        {
            member.ignored = ignored;
            state.sleep.changed(percentage);
        }
    }

    pub(in crate::play) fn sleep_leave(&self, id: i32) {
        let mut state = self.0.lock().unwrap();
        let percentage = state.rules.values.players_sleeping_percentage;
        let sleep = &mut state.sleep;
        if sleep.players.remove(&id).is_some_and(|m| !m.spectator) {
            sleep.active -= 1;
            sleep.timers.remove(&id);
            sleep.changed(percentage);
        }
    }

    pub(in crate::play) fn restore_sleeper(&self, id: i32, elapsed: i32) {
        let mut state = self.0.lock().unwrap();
        let percentage = state.rules.values.players_sleeping_percentage;
        let sleep = &mut state.sleep;
        if sleep.players.get(&id).is_some_and(|p| !p.spectator)
            && let std::collections::hash_map::Entry::Vacant(e) = sleep.timers.entry(id)
        {
            e.insert(elapsed.min(100));
            sleep.changed(percentage);
        }
    }

    pub(in crate::play) fn begin_sleep(&self, id: i32, force: bool, check_deep: bool) -> bool {
        let mut state = self.0.lock().unwrap();
        if !force && !state.dark_outside() {
            return false;
        }
        let percentage = state.rules.values.players_sleeping_percentage;
        let sleep = &mut state.sleep;
        let Some(member) = sleep.players.get_mut(&id) else {
            return false;
        };
        if member.spectator || member.wake.is_some() || sleep.timers.contains_key(&id) {
            return false;
        }
        member.check_deep = check_deep;
        sleep.timers.insert(id, 0);
        sleep.changed(percentage);
        true
    }

    /// The player's connection serializes entry, this decision and departure.
    /// A different player's vote may already have queued a wake in the meantime.
    pub(in crate::play) fn finish_deep_sleep(&self, id: i32, cancelled: bool) {
        let sleep = &mut self.0.lock().unwrap().sleep;
        if let Some(member) = sleep.players.get_mut(&id)
            && std::mem::take(&mut member.check_deep)
            && cancelled
            && let Some(ticks) = sleep.timers.get_mut(&id).or(member.wake.as_mut())
        {
            *ticks = i32::MIN;
        }
    }

    pub(in crate::play) fn stop_sleep(&self, id: i32) {
        let mut state = self.0.lock().unwrap();
        let percentage = state.rules.values.players_sleeping_percentage;
        let sleep = &mut state.sleep;
        if let Some(member) = sleep.players.get_mut(&id) {
            member.wake = None;
            member.check_deep = false;
        }
        if sleep.timers.remove(&id).is_some() {
            sleep.changed(percentage);
        }
    }

    /// Consume a pending wakeup and the latest (asleep, needed) overlay.
    pub(in crate::play) fn poll_sleep(&self, id: i32) -> (bool, Option<(i32, i32)>) {
        let sleep = &mut self.0.lock().unwrap().sleep;
        let Some(member) = sleep.players.get_mut(&id) else {
            return (false, None);
        };
        let notice = if member.seen != sleep.revision {
            member.seen = sleep.revision;
            sleep.announcement
        } else {
            None
        };
        (member.wake.take().is_some(), notice)
    }
}

#[test]
fn ignored_players_vote_once_and_spectators_do_not_vote() {
    let mut sleep = Sleep { active: 2, ..Default::default() };
    for id in 1..=3 {
        sleep.players.insert(id, Member {
            spectator: id == 3,
            ignored: id != 1,
            wake: None,
            check_deep: false,
            seen: 0,
        });
    }
    sleep.changed(100);
    assert_eq!(sleep.announcement, None);
    sleep.timers.insert(1, 1);
    sleep.changed(100);
    assert_eq!(sleep.announcement, Some((2, 2)));
    sleep.timers.insert(2, 1);
    sleep.changed(100);
    assert_eq!(sleep.announcement, Some((2, 2)));
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn clock_skip_veto_retries_without_holding_time_lock_and_still_resets_rain() -> std::io::Result<()>
{
    use crate::level::WeatherData;
    use crate::weather::WeatherClock;
    use std::sync::Arc;
    let time = super::tests::test_time();
    let live = Arc::downgrade(&time.0);
    let listener: ClockTimeSkipEvents = Arc::new(move |now, skip| {
        let clock = live.upgrade().unwrap();
        let state = clock
            .try_lock()
            .expect("listener must be able to read the clock");
        assert_eq!(state.clocks.state(OVERWORLD).unwrap().total_ticks, now);
        assert_eq!(now + skip, 24_000);
        match now {
            14_001 => None,
            14_002 => Some(-14_003),
            _ => panic!("unexpected vote at {now}"),
        }
    });
    time.configure_sleep(Default::default(), Some(listener));
    {
        let mut state = time.0.lock().unwrap();
        state.clocks.set_total_ticks(OVERWORLD, 14_000)?;
        state.sleeping.rain_stops_after_sleep = true;
        state.weather.clock = WeatherClock::new(WeatherData {
            rain_time: 1000,
            thunder_time: 1000,
            clear_weather_time: 0,
            raining: true,
            thundering: false,
        });
    }
    time.sleep_join(1, false);
    time.restore_sleeper(1, 99);
    time.tick_global(1, true);
    assert!(!time.poll_sleep(1).0);
    assert!(!time.0.lock().unwrap().weather.clock.data.raining);
    time.tick_global(2, true);
    assert!(time.poll_sleep(1).0);
    assert_eq!(
        time.0.lock().unwrap().clocks.state(OVERWORLD)?.total_ticks,
        -1
    );
    Ok(())
}
