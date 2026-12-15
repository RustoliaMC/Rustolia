use super::*;
use crate::components::{boolean, compound, list, string, unsigned_byte};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FireworkShape {
    SmallBall,
    LargeBall,
    Star,
    Creeper,
    Burst,
}

#[derive(Clone, Debug, Default)]
pub struct FireworkExplosionPredicate {
    pub shape: Option<FireworkShape>,
    pub twinkle: Option<bool>,
    pub trail: Option<bool>,
}

impl FireworkExplosionPredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::from_json(value)
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            shape: optional(fields, "shape", decode)?,
            twinkle: optional(fields, "has_twinkle", decode)?,
            trail: optional(fields, "has_trail", decode)?,
        })
    }

    fn matches_value(&self, value: &Tag) -> bool {
        let Some(fields) = compound(value) else {
            return false;
        };
        let shape = || {
            fields
                .get("shape")
                .and_then(string)
                .and_then(|s| decode(&Value::String(s)).ok())
        };
        self.shape.is_none_or(|expected| shape() == Some(expected))
            && self.twinkle.is_none_or(|expected| {
                expected == fields.get("has_twinkle").and_then(boolean).unwrap_or(false)
            })
            && self.trail.is_none_or(|expected| {
                expected == fields.get("has_trail").and_then(boolean).unwrap_or(false)
            })
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        component_matches(components, "minecraft:firework_explosion", |value| {
            self.matches_value(value)
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct FireworksPredicate {
    pub explosions: Option<CollectionPredicate<FireworkExplosionPredicate>>,
    pub flight_duration: Bounds<i32>,
}

impl FireworksPredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            explosions: optional(fields, "explosions", |value| {
                CollectionPredicate::from_json(value, FireworkExplosionPredicate::from_json)
            })?,
            flight_duration: optional(fields, "flight_duration", Bounds::from_json)?
                .unwrap_or_default(),
        })
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        component_matches(components, "minecraft:fireworks", |value| {
            let Some(fields) = compound(value) else {
                return false;
            };
            self.explosions.as_ref().is_none_or(|test| {
                test.matches(
                    fields.get("explosions").and_then(list).unwrap_or_default(),
                    FireworkExplosionPredicate::matches_value,
                )
            }) && self.flight_duration.matches(
                fields
                    .get("flight_duration")
                    .and_then(unsigned_byte)
                    .unwrap_or(0),
            )
        })
    }
}
