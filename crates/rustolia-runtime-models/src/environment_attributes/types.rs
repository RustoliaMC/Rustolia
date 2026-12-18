use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ambient::{AmbientParticle, AmbientSounds, BackgroundMusic, ParticleOptions};
use super::lerp::LerpFunction;
use super::modifier::MobSpawnSettings;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AttributeRange {
    #[default]
    Any,
    Float {
        min: f32,
        max: f32,
    },
}

impl AttributeRange {
    pub const UNIT_FLOAT: Self = Self::of_float(0.0, 1.0);
    pub const UNIT_FLOAT_EPSILON: Self = Self::of_float(0.0, 0.9999999);
    pub const NON_NEGATIVE_FLOAT: Self = Self::of_float(0.0, f32::INFINITY);

    pub const fn of_float(min: f32, max: f32) -> Self {
        Self::Float { min, max }
    }

    pub fn validate(self, value: f32) -> bool {
        match self {
            Self::Any => true,
            Self::Float { min, max } => value >= min && value <= max,
        }
    }

    pub fn sanitize(self, value: f32) -> f32 {
        match self {
            Self::Float { min, .. } if value < min => min,
            Self::Float { max, .. } if value > max || (max.is_nan() && !value.is_nan()) => max,
            _ => value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriState {
    True,
    False,
    Default,
}

impl TriState {
    pub fn to_boolean(self, default: bool) -> bool {
        match self {
            Self::True => true,
            Self::False => false,
            Self::Default => default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoonPhase {
    FullMoon,
    WaningGibbous,
    ThirdQuarter,
    WaningCrescent,
    NewMoon,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BedRuleKind {
    Always,
    WhenDark,
    Never,
}

impl BedRuleKind {
    pub fn test(self, is_dark: bool) -> bool {
        match self {
            Self::Always => true,
            Self::WhenDark => is_dark,
            Self::Never => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BedRule {
    pub can_sleep: BedRuleKind,
    pub can_set_spawn: BedRuleKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub destroy_on_use: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub destroy_on_leave: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<Value>,
}

impl BedRule {
    pub const DESTROY_ON_USE: Self = Self {
        can_sleep: BedRuleKind::Never,
        can_set_spawn: BedRuleKind::Never,
        destroy_on_use: true,
        destroy_on_leave: false,
        error_message: None,
    };

    pub fn can_sleep_when_dark() -> Self {
        Self {
            can_sleep: BedRuleKind::WhenDark,
            can_set_spawn: BedRuleKind::Always,
            destroy_on_use: false,
            destroy_on_leave: false,
            error_message: Some(json!({"translate": "block.minecraft.bed.no_sleep"})),
        }
    }

    pub fn destroy_on_leave() -> Self {
        Self {
            can_set_spawn: BedRuleKind::Never,
            destroy_on_leave: true,
            ..Self::can_sleep_when_dark()
        }
    }

    pub fn can_sleep(&self, is_dark: bool) -> bool {
        self.can_sleep.test(is_dark)
    }

    pub fn can_set_spawn(&self, is_dark: bool) -> bool {
        self.can_set_spawn.test(is_dark)
    }
}

/// Values are tagged so heterogeneous attribute maps can check types without downcasts.
#[derive(Clone, Debug, PartialEq)]
pub enum AttributeValue {
    Boolean(bool),
    TriState(TriState),
    Float(f32),
    Rgb([f32; 3]),
    Argb([f32; 4]),
    Integer(i32),
    MoonPhase(MoonPhase),
    Activity(String),
    BedRule(BedRule),
    Particle(ParticleOptions),
    AmbientParticles(Vec<AmbientParticle>),
    BackgroundMusic(BackgroundMusic),
    AmbientSounds(AmbientSounds),
    MobSpawnSettings(MobSpawnSettings),
}

macro_rules! attribute_types {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum AttributeType { $($variant),+ }

        pub struct AttributeTypes;

        impl AttributeTypes {
            pub const ALL: &[AttributeType] = &[$(AttributeType::$variant),+];

            pub fn get(key: &str) -> Option<AttributeType> {
                let key = key.strip_prefix("minecraft:").unwrap_or(key);
                match key {
                    $($name => Some(AttributeType::$variant),)+
                    _ => None,
                }
            }
        }

        impl AttributeType {
            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("minecraft:", $name),)+
                }
            }
        }
    };
}

attribute_types! {
    Boolean => "boolean",
    TriState => "tri_state",
    Float => "float",
    AngleDegrees => "angle_degrees",
    Rgb => "rgb_color",
    Argb => "argb_color",
    Integer => "integer",
    MoonPhase => "moon_phase",
    Activity => "activity",
    BedRule => "bed_rule",
    Particle => "particle",
    AmbientParticles => "ambient_particles",
    BackgroundMusic => "background_music",
    AmbientSounds => "ambient_sounds",
    MobSpawnSettings => "mob_spawn_settings",
}

impl AttributeType {
    pub fn accepts(self, value: &AttributeValue) -> bool {
        use AttributeValue as V;
        matches!(
            (self, value),
            (Self::Boolean, V::Boolean(_))
                | (Self::TriState, V::TriState(_))
                | (Self::Float | Self::AngleDegrees, V::Float(_))
                | (Self::Rgb, V::Rgb(_))
                | (Self::Argb, V::Argb(_))
                | (Self::Integer, V::Integer(_))
                | (Self::MoonPhase, V::MoonPhase(_))
                | (Self::Activity, V::Activity(_))
                | (Self::BedRule, V::BedRule(_))
                | (Self::Particle, V::Particle(_))
                | (Self::AmbientParticles, V::AmbientParticles(_))
                | (Self::BackgroundMusic, V::BackgroundMusic(_))
                | (Self::AmbientSounds, V::AmbientSounds(_))
                | (Self::MobSpawnSettings, V::MobSpawnSettings(_))
        )
    }

    pub fn to_float(self, value: &AttributeValue) -> Option<f32> {
        match (self, value) {
            (Self::Float | Self::AngleDegrees, AttributeValue::Float(value)) => Some(*value),
            (Self::Integer, AttributeValue::Integer(value)) => Some(*value as f32),
            _ => None,
        }
    }

    pub fn to_int(self, value: &AttributeValue) -> Option<i32> {
        match (self, value) {
            (Self::Integer, AttributeValue::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    fn interpolate(
        self,
        alpha: f32,
        from: AttributeValue,
        to: AttributeValue,
        threshold: f32,
    ) -> AttributeValue {
        assert!(
            self.accepts(&from) && self.accepts(&to),
            "attribute interpolation type mismatch"
        );
        use AttributeValue as V;
        match (from, to) {
            (V::Float(from), V::Float(to)) => V::Float(LerpFunction::float(alpha, from, to)),
            (V::Integer(from), V::Integer(to)) => {
                V::Integer(LerpFunction::integer(alpha, from, to))
            }
            (V::Rgb(from), V::Rgb(to)) => V::Rgb(LerpFunction::color_components(alpha, from, to)),
            (V::Argb(from), V::Argb(to)) => {
                V::Argb(LerpFunction::color_components(alpha, from, to))
            }
            (V::AmbientParticles(from), V::AmbientParticles(to)) => V::AmbientParticles(
                LerpFunction::list_cross_fade(alpha, from, to, |mut item, weight| {
                    item.probability *= weight;
                    item
                }),
            ),
            (from, to) => LerpFunction::step(alpha, from, to, threshold),
        }
    }

    pub fn keyframe_lerp(
        self,
        alpha: f32,
        from: AttributeValue,
        to: AttributeValue,
    ) -> AttributeValue {
        self.interpolate(alpha, from, to, 1.0)
    }

    pub fn state_change_lerp(
        self,
        alpha: f32,
        from: AttributeValue,
        to: AttributeValue,
    ) -> AttributeValue {
        self.interpolate(alpha, from, to, 0.0)
    }

    pub fn spatial_lerp(
        self,
        alpha: f32,
        from: AttributeValue,
        to: AttributeValue,
    ) -> AttributeValue {
        self.interpolate(alpha, from, to, 0.5)
    }

    pub fn partial_tick_lerp(
        self,
        alpha: f32,
        from: AttributeValue,
        to: AttributeValue,
    ) -> AttributeValue {
        if let (Self::AngleDegrees, AttributeValue::Float(from), AttributeValue::Float(to)) =
            (self, &from, &to)
        {
            return AttributeValue::Float(LerpFunction::degrees(alpha, *from, *to, 90.0));
        }
        self.interpolate(alpha, from, to, 0.0)
    }
}

#[derive(Debug)]
pub struct EnvironmentAttribute {
    pub key: &'static str,
    pub attribute_type: AttributeType,
    pub range: AttributeRange,
    pub syncable: bool,
    pub positional: bool,
    pub spatially_interpolated: bool,
    pub full_resolution_biomes: bool,
    pub(crate) default: fn() -> AttributeValue,
}

impl EnvironmentAttribute {
    pub const fn new(
        key: &'static str,
        attribute_type: AttributeType,
        default: fn() -> AttributeValue,
    ) -> Self {
        Self {
            key,
            attribute_type,
            default,
            range: AttributeRange::Any,
            syncable: false,
            positional: true,
            spatially_interpolated: false,
            full_resolution_biomes: false,
        }
    }

    pub fn default_value(&self) -> AttributeValue {
        let value = (self.default)();
        assert!(
            self.attribute_type.accepts(&value),
            "default type mismatch for {}",
            self.key
        );
        value
    }

    pub fn validate_value(&self, value: &AttributeValue) -> bool {
        self.attribute_type.accepts(value)
            && match value {
                AttributeValue::Float(value) => self.range.validate(*value),
                _ => true,
            }
    }

    pub fn sanitize_value(&self, value: AttributeValue) -> AttributeValue {
        assert!(
            self.attribute_type.accepts(&value),
            "value type mismatch for {}",
            self.key
        );
        match value {
            AttributeValue::Float(value) => AttributeValue::Float(self.range.sanitize(value)),
            _ => value,
        }
    }
}
