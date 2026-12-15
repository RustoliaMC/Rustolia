//! A weather-capable dimension's timers, raw levels and change packets.
//! Only the timers and target flags are saved. ServerLevel.prepareWeather
//! reconstructs initial intensities from the flags on every load.
mod saved;
pub(crate) use saved::SavedWeather;

use crate::level::WeatherData;
use crate::random::RandomSource;
use std::io;

/// Overworld weather targets shared by the command and natural timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}

impl Weather {
    pub fn translation_key(self) -> &'static str {
        match self {
            Self::Clear => "commands.weather.set.clear",
            Self::Rain => "commands.weather.set.rain",
            Self::Thunder => "commands.weather.set.thunder",
        }
    }

    fn sample_duration(self, rng: &mut impl RandomSource) -> i32 {
        let (min, max) = match self {
            Self::Clear => (12_000, 180_000),
            Self::Rain => (12_000, 24_000),
            Self::Thunder => (3_600, 15_600),
        };
        rng.next_int_inclusive(min, max)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherLevels {
    pub rain: f32,
    pub thunder: f32,
}

impl WeatherLevels {
    pub fn is_raining(self) -> bool {
        f64::from(self.rain) > 0.2
    }

    pub fn is_thundering(self) -> bool {
        f64::from(self.thunder * self.rain) > 0.9
    }

    /// CraftBukkit sends the threshold event before each changed raw level.
    /// IDs 2 and 1 are the ServerPlayer.setPlayerWeather choices for rain
    /// and clear, respectively. Each body belongs to game event packet 39.
    pub fn changes_since(self, old: Self) -> impl Iterator<Item = [u8; 5]> {
        let event = |id, value: f32| {
            let [a, b, c, d] = value.to_be_bytes();
            [id, a, b, c, d]
        };
        let raining = self.is_raining();
        [
            (raining != old.is_raining()).then(|| event(if raining { 2 } else { 1 }, 0.)),
            (self.rain != old.rain).then(|| event(7, self.rain)),
            (self.thunder != old.thunder).then(|| event(8, self.thunder)),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherClock {
    pub data: WeatherData,
    pub levels: WeatherLevels,
}

fn advance(timer: &mut i32, active: &mut bool, target: Weather, rng: &mut impl RandomSource) {
    if *timer > 0 {
        *timer -= 1;
        if *timer == 0 {
            *active = !*active;
        }
    } else {
        let interval = if *active { target } else { Weather::Clear };
        *timer = interval.sample_duration(rng);
    }
}

impl WeatherClock {
    pub fn new(data: WeatherData) -> Self {
        let (rain, thunder) = data.initial_levels();
        Self {
            data,
            levels: WeatherLevels { rain, thunder },
        }
    }

    /// WeatherCommand sets both storm timers to the same duration, even
    /// for ordinary rain. Raw intensities still change on subsequent ticks.
    pub(crate) fn command(
        &mut self,
        target: Weather,
        duration: Option<i32>,
        rng: &mut impl RandomSource,
    ) -> io::Result<i32> {
        if duration.is_some_and(|ticks| ticks < 1) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "weather duration must be at least one tick",
            ));
        }
        let ticks = duration.unwrap_or_else(|| target.sample_duration(rng));
        let raining = target != Weather::Clear;
        let rain_time = if raining { ticks } else { 0 };
        self.data = WeatherData {
            clear_weather_time: if raining { 0 } else { ticks },
            rain_time,
            thunder_time: rain_time,
            raining,
            thundering: target == Weather::Thunder,
        };
        // Brigadier returns the input, including -1 for a sampled duration.
        Ok(duration.unwrap_or(-1))
    }

    /// The global owner calls this once per game tick. A paused tick skips
    /// the entire operation. The game rule alone only freezes the timers.
    pub fn tick(&mut self, advance_weather: bool, rng: &mut impl RandomSource) {
        let data = &mut self.data;
        if advance_weather {
            if data.clear_weather_time > 0 {
                data.clear_weather_time -= 1;
                data.thunder_time = i32::from(!data.thundering);
                data.rain_time = i32::from(!data.raining);
                data.thundering = false;
                data.raining = false;
            } else {
                // Order matters when both intervals need random draws.
                advance(
                    &mut data.thunder_time,
                    &mut data.thundering,
                    Weather::Thunder,
                    rng,
                );
                advance(&mut data.rain_time, &mut data.raining, Weather::Rain, rng);
            }
        }
        let step = |level: f32, active| (level + if active { 0.01 } else { -0.01 }).clamp(0., 1.);
        self.levels.thunder = step(self.levels.thunder, data.thundering);
        self.levels.rain = step(self.levels.rain, data.raining);
    }

    /// Weather portion of a successful sleep vote. The next weather tick
    /// starts changing intensities, so this emits no immediate packet.
    pub fn sleep(&mut self, advance_weather: bool, stop_rain: bool, stop_thunder: bool) {
        if advance_weather && self.levels.is_raining() {
            let data = &mut self.data;
            if stop_rain || !data.raining {
                data.raining = false;
                data.rain_time = 0;
            }
            if stop_thunder || !data.thundering {
                data.thundering = false;
                data.thunder_time = 0;
            }
        }
    }
}
