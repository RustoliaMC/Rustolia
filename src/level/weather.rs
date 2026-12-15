//! The dimension-local WeatherData.TYPE state before the first weather tick.
use super::{Dimension, invalid, saved};
use crate::nbt::{Compound, Tag};
use std::io;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeatherData {
    pub clear_weather_time: i32,
    pub rain_time: i32,
    pub thunder_time: i32,
    pub raining: bool,
    pub thundering: bool,
}

impl WeatherData {
    pub fn from_nbt(root: &Compound) -> io::Result<Self> {
        let fields = saved::data(root)?;
        let bad = |key: &str| invalid(format!("missing or invalid saved weather {key}"));
        let ticks = |key: &str| match fields.get(key) {
            Some(&Tag::Int(value)) => Ok(value),
            _ => Err(bad(key)),
        };
        let flag = |key: &str| match fields.get(key) {
            Some(&Tag::Byte(value)) => Ok(value != 0),
            _ => Err(bad(key)),
        };
        Ok(Self {
            clear_weather_time: ticks("clear_weather_time")?,
            rain_time: ticks("rain_time")?,
            thunder_time: ticks("thunder_time")?,
            raining: flag("raining")?,
            thundering: flag("thundering")?,
        })
    }

    /// ServerLevel.prepareWeather for a weather-capable dimension returns
    /// full initial intensity only when rain is active. The saved thunder
    /// flag is independent and can remain set during clear weather.
    pub fn initial_levels(self) -> (f32, f32) {
        if self.raining {
            (1., if self.thundering { 1. } else { 0. })
        } else {
            (0., 0.)
        }
    }
}

impl Dimension {
    pub fn weather_path(&self) -> PathBuf {
        self.data_dir().join("minecraft/weather.dat")
    }

    pub(crate) fn weather_document(&self) -> io::Result<Option<Compound>> {
        self.read_small_saved_data(&self.weather_path())
    }

    pub fn weather(&self) -> io::Result<Option<WeatherData>> {
        self.weather_document()?
            .as_ref()
            .map(WeatherData::from_nbt)
            .transpose()
    }
}
