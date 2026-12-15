//! Weighted and noise-based block states. Provider noise is independent
//! of the chunk seed. The slow and fast channels start at the same seed.
use super::*;
use crate::noise::NoiseStack;
use crate::registry::RegistrySnapshot;
use crate::terrain::read::{float, int, list, normal, text};
use serde_json::Value;
mod flowers;
pub(crate) use flowers::Flowers;

#[derive(Clone, Copy)]
pub(super) enum Support {
    Vegetation,
    Dry,
    Sturdy,
    Mushroom,
    Lily,
    Nether(u8),
    Any,
}

#[derive(Clone, Copy)]
pub(super) struct Plant {
    pub state: u32,
    pub upper: Option<u32>,
    pub support: Support,
}

// Position in this list selects one bit of PlantState.nether_support.
pub(super) const NETHER_PLANTS: [&str; 5] = [
    "crimson_roots",
    "warped_roots",
    "nether_sprouts",
    "crimson_fungus",
    "warped_fungus",
];

impl Plant {
    fn read(v: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let name = if v.is_string() {
            text(v)?
        } else {
            text(&v["id"])?
        };
        let state = if v.is_string() {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("unknown vegetation state"))?
        } else {
            crate::terrain::ore::common::state(v, registry)?
        };
        let upper = if matches!(
            name,
            "minecraft:tall_grass"
                | "minecraft:large_fern"
                | "minecraft:sunflower"
                | "minecraft:lilac"
                | "minecraft:rose_bush"
                | "minecraft:peony"
        ) {
            Some(
                registry
                    .block_state_id(name, &[("half", "upper")])
                    .ok_or_else(|| invalid("missing plant upper half"))?,
            )
        } else {
            None
        };
        let support = match name {
            "minecraft:dead_bush" | "minecraft:short_dry_grass" | "minecraft:tall_dry_grass" => {
                Support::Dry
            }
            "minecraft:brown_mushroom" | "minecraft:red_mushroom" => Support::Mushroom,
            "minecraft:leaf_litter" => Support::Sturdy,
            "minecraft:lily_pad" => Support::Lily,
            // Fire patches already test air and the exact substrate.
            "minecraft:pumpkin" | "minecraft:melon" | "minecraft:fire" | "minecraft:soul_fire" => {
                Support::Any
            }
            _ => name
                .strip_prefix("minecraft:")
                .and_then(|id| NETHER_PLANTS.iter().position(|&n| n == id))
                .map_or(Support::Vegetation, |index| Support::Nether(1 << index)),
        };
        Ok(Self {
            state,
            upper,
            support,
        })
    }
}

pub(super) enum Provider {
    Fixed(Plant),
    Weighted(Vec<(i32, Plant)>, i32),
    Noise(Box<Sampler>, Vec<Plant>),
    Dual {
        fast: Box<Sampler>,
        slow: Box<Sampler>,
        states: Vec<Plant>,
        min: i32,
        max: i32,
    },
    Threshold {
        noise: Box<Sampler>,
        threshold: f32,
        chance: f32,
        default: Plant,
        low: Vec<Plant>,
        high: Vec<Plant>,
    },
}

pub(super) struct Sampler {
    noise: NoiseStack,
    scale: f32,
}

impl Sampler {
    fn read(v: &Value, prefix: &str) -> io::Result<Box<Self>> {
        let seed = v["seed"]
            .as_i64()
            .ok_or_else(|| invalid("invalid provider seed"))?;
        let scale = float(&v[format!("{prefix}scale")])?;
        let params = normal(&v[format!("{prefix}noise")])?;
        let noise = params.create(&mut WorldgenRandom::new(LegacyRandomSource::new(seed)));
        Ok(Box::new(Self { noise, scale }))
    }

    fn fast(&self, pos: [i32; 3]) -> f32 {
        let [x, y, z] = pos.map(|n| f64::from(n) * f64::from(self.scale));
        self.noise.get(x, y, z)
    }

    fn slow(&self, pos: [i32; 3]) -> f32 {
        let [x, y, z] = pos.map(|n| f64::from(n as f32 * self.scale));
        self.noise.get(x, y, z)
    }
}

fn index(noise: f32, count: usize) -> usize {
    (((1. + noise) * 0.5).clamp(0., 0.9999) * count as f32) as usize
}

impl Provider {
    pub(super) fn sample(&self, [x, y, z]: [i32; 3], random: &mut impl RandomSource) -> Plant {
        let pos = [x, y, z];
        match self {
            Self::Fixed(p) => *p,
            Self::Weighted(entries, weight) => {
                let n = random.next_bounded(*weight);
                entries
                    .iter()
                    .find(|(threshold, _)| *threshold > n)
                    .unwrap()
                    .1
            }
            Self::Noise(noise, states) => states[index(noise.fast(pos), states.len())],
            Self::Threshold {
                noise,
                threshold,
                chance,
                default,
                low,
                high,
            } => {
                if noise.fast(pos) < *threshold {
                    low[random.next_bounded(low.len() as i32) as usize]
                } else if random.next_float() < *chance {
                    high[random.next_bounded(high.len() as i32) as usize]
                } else {
                    *default
                }
            }
            Self::Dual {
                fast,
                slow,
                states,
                min,
                max,
            } => {
                let t = ((f64::from(slow.slow(pos)) + 1.) * 0.5).clamp(0., 1.);
                let n = (f64::from(*min) + t * f64::from(max + 1 - min)) as usize;
                // The candidates are pure noise lookups. Only materialize
                // the selected one, using Java's single-precision slow scale.
                let i = index(fast.fast(pos), n) as i32;
                let sample = slow.slow([x + i * 54545, y, z + i * 34234]);
                states[index(sample, states.len())]
            }
        }
    }

    pub(super) fn read(
        v: &Value,
        providers: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let v = if v.is_string() {
            &providers[text(v)?]
        } else {
            v
        };
        let plants = |key: &str| {
            let values = list(&v[key])?;
            if values.is_empty() {
                return Err(invalid("empty vegetation provider"));
            }
            values
                .iter()
                .map(|v| Plant::read(v, registry))
                .collect::<io::Result<Vec<_>>>()
        };
        Ok(match v["type"].as_str() {
            None => Self::Fixed(Plant::read(v, registry)?),
            Some("minecraft:weighted") => {
                let mut choices = vec![];
                let mut total = 0;
                for row in list(&v["entries"])? {
                    let weight = int(&row["weight"])?;
                    if !(1..=65535).contains(&weight) {
                        return Err(invalid("invalid vegetation weight"));
                    }
                    total += weight;
                    choices.push((total, Plant::read(&row["data"], registry)?));
                }
                if total == 0 {
                    return Err(invalid("empty weighted vegetation"));
                }
                Self::Weighted(choices, total)
            }
            Some("minecraft:noise") => Self::Noise(Sampler::read(v, "")?, plants("states")?),
            Some("minecraft:noise_threshold") => {
                let threshold = float(&v["threshold"])?;
                let chance = float(&v["high_chance"])?;
                if !(-1.0..=1.0).contains(&threshold) || !(0.0..=1.0).contains(&chance) {
                    return Err(invalid("invalid flower thresholds"));
                }
                Self::Threshold {
                    noise: Sampler::read(v, "")?,
                    threshold,
                    chance,
                    default: Plant::read(&v["default_state"], registry)?,
                    low: plants("low_states")?,
                    high: plants("high_states")?,
                }
            }
            Some("minecraft:dual_noise") => {
                let [low, high] = list(&v["variety"])? else {
                    return Err(invalid("invalid vegetation variety"));
                };
                let (min, max) = (int(low)?, int(high)?);
                if !(1..=64).contains(&min) || !(min..=64).contains(&max) {
                    return Err(invalid("invalid vegetation variety"));
                }
                Self::Dual {
                    fast: Sampler::read(v, "")?,
                    slow: Sampler::read(v, "slow_")?,
                    states: plants("states")?,
                    min,
                    max,
                }
            }
            _ => return Err(invalid("unsupported vegetation provider")),
        })
    }
}
