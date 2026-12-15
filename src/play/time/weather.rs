use super::{GameRuleAccess, State, Time, sleep::NightSkip};
use crate::level::{BuiltinDimension, WeatherData};
use crate::play::{LocalServer, World};
use crate::weather::{Weather, WeatherClock};
use std::io;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherCause {
    Natural,
    Command,
    Sleep,
}

/// The last two arguments select thunder (rather than rain) and its
/// requested state. False cancels only that flag, never the sibling event.
pub type WeatherEvents =
    Arc<dyn Fn(BuiltinDimension, WeatherCause, bool, bool) -> bool + Send + Sync>;

impl GameRuleAccess {
    pub fn weather(&self) -> Option<WeatherData> {
        Some(self.state.upgrade()?.lock().ok()?.weather.clock.data)
    }

    pub fn bright_outside(&self) -> Option<bool> {
        Some(!self.state.upgrade()?.lock().ok()?.dark_outside())
    }

    fn edit_weather(&self, update: impl FnOnce(&mut WeatherData)) -> Option<()> {
        let owner = self.live.upgrade()?;
        if !owner.owns_global() || owner.is_stopped() {
            return None;
        }
        let state = self.state.upgrade()?;
        let mut state = state.lock().ok()?;
        update(&mut state.weather.clock.data);
        Some(())
    }

    pub fn set_weather_duration(&self, target: Weather, ticks: i32) -> bool {
        self.edit_weather(|data| match target {
            Weather::Rain => data.rain_time = ticks,
            Weather::Thunder => data.thunder_time = ticks,
            Weather::Clear => data.clear_weather_time = ticks,
        })
        .is_some()
    }

    /// CraftWorld resets both duration counters even when the listener
    /// vetoes the flag change. In that case retain any nested flag edit.
    pub fn set_weather_flag(&self, thunder: bool, enabled: Option<bool>) -> bool {
        self.edit_weather(|data| {
            data.clear_weather_time = 0;
            if thunder {
                data.thunder_time = 0;
                if let Some(value) = enabled {
                    data.thundering = value;
                }
            } else {
                data.rain_time = 0;
                if let Some(value) = enabled {
                    data.raining = value;
                }
            }
        })
        .is_some()
    }
}

impl State {
    /// WeatherData publishes all timers before calling either veto. Restore
    /// only pending flags and intensities until the two decisions complete.
    pub(super) fn stage_weather(&mut self, previous: WeatherClock) -> Option<(bool, bool)> {
        let data = &mut self.weather.clock.data;
        let target = (data.raining, data.thundering);
        if target == (previous.data.raining, previous.data.thundering)
            || self.events.as_ref()?.weather.is_none()
        {
            return None;
        }
        (data.raining, data.thundering) = (previous.data.raining, previous.data.thundering);
        self.weather.clock.levels = previous.levels;
        Some(target)
    }
}

impl Time {
    pub(in crate::play) fn configure_weather(
        &self,
        id: BuiltinDimension,
        events: Option<WeatherEvents>,
    ) {
        if let Some(callback) = events {
            let mut state = self.0.lock().unwrap();
            state.events.get_or_insert_with(Default::default).weather = Some((id, callback));
        }
    }

    // A listener may recursively set weather, edit a timer or change a
    // game rule. Re-read each flag and commit only the requested one.
    fn change_weather_flag(&self, cause: WeatherCause, thunder: bool, enabled: bool) {
        let listener = {
            let state = self.0.lock().unwrap();
            let data = state.weather.clock.data;
            let old = if thunder {
                data.thundering
            } else {
                data.raining
            };
            if old == enabled {
                return;
            }
            state
                .events
                .as_ref()
                .and_then(|events| events.weather.clone())
        };
        if let Some((id, callback)) = listener
            && !callback(id, cause, thunder, enabled)
        {
            return;
        }
        let mut state = self.0.lock().unwrap();
        if thunder {
            state.weather.clock.data.thundering = enabled;
        } else {
            state.weather.clock.data.raining = enabled;
        }
    }

    pub(super) fn finish_weather_tick(&self, rain: bool, thunder: bool) -> Option<NightSkip> {
        self.change_weather_flag(WeatherCause::Natural, true, thunder);
        self.change_weather_flag(WeatherCause::Natural, false, rain);
        let mut state = self.0.lock().unwrap();
        let State {
            weather,
            weather_rng,
            ..
        } = &mut *state;
        // Timers and random samples were resolved before the callbacks.
        weather.clock.tick(false, weather_rng);
        state.tick_sleep()
    }

    pub(super) fn reset_weather_for_sleep(&self) {
        let settings = self.sleep_settings();
        if settings.rain_stops_after_sleep {
            self.change_weather_flag(WeatherCause::Sleep, false, false);
        }
        {
            let mut state = self.0.lock().unwrap();
            if !state.weather.clock.data.raining {
                state.weather.clock.data.rain_time = 0;
            }
        }
        if settings.thunder_stops_after_sleep {
            self.change_weather_flag(WeatherCause::Sleep, true, false);
        }
        let mut state = self.0.lock().unwrap();
        if !state.weather.clock.data.thundering {
            state.weather.clock.data.thunder_time = 0;
        }
    }

    pub(in crate::play) fn set_weather(
        &self,
        world: &World,
        target: Weather,
        duration: Option<i32>,
    ) -> io::Result<i32> {
        let apply = move |time: &Time| {
            let mut state = time.0.lock().unwrap();
            let State {
                weather,
                weather_rng,
                ..
            } = &mut *state;
            let previous = weather.clock;
            let result = weather.clock.command(target, duration, weather_rng)?;
            if let Some((rain, thunder)) = state.stage_weather(previous) {
                drop(state);
                time.change_weather_flag(WeatherCause::Command, false, rain);
                time.change_weather_flag(WeatherCause::Command, true, thunder);
            }
            Ok(result)
        };
        if world.live.owns_global() && !world.live.is_stopped() {
            return apply(self);
        }
        self.on_global(world, apply)
    }
}

impl LocalServer {
    /// Apply a weather command on the global owner. Durations are ticks.
    /// Omitting the duration samples the vanilla interval and returns -1.
    pub fn set_weather(&self, target: Weather, duration: Option<i32>) -> io::Result<i32> {
        self.time.set_weather(&self.world, target, duration)
    }
}
