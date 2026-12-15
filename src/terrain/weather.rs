//! Biome temperature noise shared by the surface and freeze passes.
use super::read::{float, invalid};
use crate::noise::{Noise, SimplexNoise};
use crate::random::{LegacyRandomSource, WorldgenRandom};
use std::sync::LazyLock;

static HEIGHT_NOISE: LazyLock<SimplexNoise> = LazyLock::new(|| {
    SimplexNoise::with_discarded_offset(
        &mut WorldgenRandom::new(LegacyRandomSource::new(1234)),
        true,
    )
});

pub(super) struct Weather {
    temperature: f32,
    frozen: bool,
}

impl Weather {
    pub(super) fn read(meta: &serde_json::Value) -> std::io::Result<Self> {
        let temperature = float(&meta["temperature"])?;
        let frozen = match meta["modifier"].as_str() {
            Some("none") => false,
            Some("frozen") => true,
            _ => return Err(invalid("invalid biome temperature modifier")),
        };
        Ok(Self {
            temperature,
            frozen,
        })
    }
}

pub(super) struct Temperature {
    frozen: [SimplexNoise; 3],
    info: SimplexNoise,
}

/// Biome.warmEnoughToRain for the live Overworld, using the same
/// temperature noise and sea level as the generator's snow pass.
pub(crate) fn warm_enough_to_rain(pos: [i32; 3], temperature: f32, frozen: bool) -> bool {
    static NOISE: LazyLock<Temperature> = LazyLock::new(Temperature::new);
    NOISE.at_height(
        pos,
        63,
        &Weather {
            temperature,
            frozen,
        },
    ) >= 0.15
}

impl Temperature {
    pub fn new() -> Self {
        let mut source = WorldgenRandom::new(LegacyRandomSource::new(3456));
        Self {
            frozen: std::array::from_fn(|_| SimplexNoise::with_discarded_offset(&mut source, true)),
            info: SimplexNoise::with_discarded_offset(
                &mut WorldgenRandom::new(LegacyRandomSource::new(2345)),
                true,
            ),
        }
    }

    pub(super) fn at_sea_level(&self, x: f64, z: f64, weather: &Weather) -> f32 {
        if weather.frozen {
            let mut large = 0.;
            let mut frequency = 1.;
            for (noise, weight) in self.frozen.iter().zip([0.14285715, 0.2857143, 0.5714286]) {
                large += noise.get_2d(x * 0.05 * frequency, z * 0.05 * frequency) * weight;
                frequency *= 0.5;
            }
            if f64::from(large * 7.) + f64::from(self.info.get_2d(x * 0.2, z * 0.2)) < 0.3
                && f64::from(self.info.get_2d(x * 0.09, z * 0.09)) < 0.8
            {
                return 0.2;
            }
        }
        weather.temperature
    }
    pub(super) fn at_height(&self, [x, y, z]: [i32; 3], sea_level: i32, weather: &Weather) -> f32 {
        let base = self.at_sea_level(f64::from(x), f64::from(z), weather);
        let level = sea_level + 17;
        if y <= level {
            return base;
        }
        // Java casts each integer to float before dividing by eight.
        let v = HEIGHT_NOISE.get_2d(f64::from(x as f32 / 8.), f64::from(z as f32 / 8.)) * 8.;
        base - (v + y as f32 - level as f32) * 0.05 / 40.
    }
}
