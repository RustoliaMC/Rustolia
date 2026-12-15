use super::super::{
    LevelBasedValue,
    codec::{dispatch, java_pow},
};
use crate::random::RandomSource;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddValue {
    pub value: LevelBasedValue,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MultiplyValue {
    pub factor: LevelBasedValue,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetValue {
    pub value: LevelBasedValue,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoveBinomial {
    pub chance: LevelBasedValue,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScaleExponentially {
    pub base: LevelBasedValue,
    pub exponent: LevelBasedValue,
}

dispatch! {
    pub enum EnchantmentValueEffect {
        Add(AddValue) => "minecraft:add",
        AllOf(super::AllOf<Self>) => "minecraft:all_of",
        Multiply(MultiplyValue) => "minecraft:multiply",
        RemoveBinomial(RemoveBinomial) => "minecraft:remove_binomial",
        Exponential(ScaleExponentially) => "minecraft:exponential",
        Set(SetValue) => "minecraft:set",
    }
}

impl EnchantmentValueEffect {
    pub fn process(&self, level: i32, random: &mut impl RandomSource, input: f32) -> f32 {
        match self {
            Self::Add(effect) => input + effect.value.calculate(level),
            Self::Multiply(effect) => input * effect.factor.calculate(level),
            Self::Set(effect) => effect.value.calculate(level),
            Self::RemoveBinomial(effect) => effect.process(level, random, input),
            Self::Exponential(effect) => {
                (f64::from(input)
                    * java_pow(
                        effect.base.calculate(level),
                        effect.exponent.calculate(level),
                    )) as f32
            }
            Self::AllOf(list) => list
                .effects
                .iter()
                .fold(input, |value, effect| effect.process(level, random, value)),
        }
    }
}

impl RemoveBinomial {
    pub fn process(&self, level: i32, random: &mut impl RandomSource, n: f32) -> f32 {
        let p = self.chance.calculate(level);
        let success = n * p;
        let failure = n * (1.0 - p);
        let drop = if n <= 128.0 || success < 20.0 || failure < 20.0 {
            let mut drop = 0i32;
            let mut trial = 0i32;
            while (trial as f32) < n {
                if random.next_float() < p {
                    drop = drop.wrapping_add(1);
                }
                trial = trial.wrapping_add(1);
            }
            drop
        } else {
            let mean = f64::from(success).floor();
            let sigma = f64::from(success * (1.0 - p)).sqrt();
            let sample = mean + random.next_gaussian() * sigma;
            let floor = sample.floor();
            let rounded = (floor + if sample - floor >= 0.5 { 1.0 } else { 0.0 }) as i64;
            (rounded as i32).clamp(0, n as i32)
        };
        n - drop as f32
    }
}
