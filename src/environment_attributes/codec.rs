//! JSON forms of the attribute codecs. World registry values carry their identifiers and payloads.

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::lerp::{argb_from_packed, pack_argb, rgb_from_packed};
use super::modifier::{
    ArgumentType, AttributeModifier, FloatWithAlpha, ModifierArgument, OperationId,
};
use super::{
    AttributeRange, AttributeType, AttributeValue, Entry, EnvironmentAttribute,
    EnvironmentAttributeMap, EnvironmentAttributes, TriState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError(String);

impl CodecError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CodecError {}

impl From<serde_json::Error> for CodecError {
    fn from(error: serde_json::Error) -> Self {
        Self::new(error.to_string())
    }
}

fn decode<T: DeserializeOwned>(input: &Value) -> Result<T, CodecError> {
    Ok(serde_json::from_value(input.clone())?)
}

fn encode<T: Serialize>(value: T) -> Result<Value, CodecError> {
    Ok(serde_json::to_value(value)?)
}

fn packed_color(input: &Value, digits: usize) -> Result<u32, CodecError> {
    if let Some(text) = input.as_str() {
        let hex = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == digits && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        return hex
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| {
                CodecError::new(format!(
                    "expected a {digits}-digit hex color prefixed with '#'"
                ))
            });
    }
    Ok(decode::<i32>(input)? as u32)
}

fn unit_float(value: f32) -> Result<(), CodecError> {
    if AttributeRange::UNIT_FLOAT.validate(value) {
        Ok(())
    } else {
        Err(CodecError::new(format!("{value} is outside [0, 1]")))
    }
}

fn non_negative_int(value: i32) -> Result<(), CodecError> {
    if value >= 0 {
        Ok(())
    } else {
        Err(CodecError::new(format!(
            "expected a non-negative integer, got {value}"
        )))
    }
}

fn identifier(text: &str) -> Result<String, CodecError> {
    let (namespace, path) = text.split_once(':').unwrap_or(("minecraft", text));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid_char =
        |ch: u8| ch.is_ascii_lowercase() || ch.is_ascii_digit() || b"_.-".contains(&ch);
    if !path.is_empty()
        && namespace.bytes().all(valid_char)
        && path.bytes().all(|ch| ch == b'/' || valid_char(ch))
    {
        Ok(format!("{namespace}:{path}"))
    } else {
        Err(CodecError::new(format!("invalid identifier {text}")))
    }
}

impl AttributeType {
    pub fn decode_value(self, input: &Value) -> Result<AttributeValue, CodecError> {
        use AttributeValue as V;
        let mut value = match self {
            Self::Boolean => V::Boolean(decode(input)?),
            Self::TriState => V::TriState(match input.as_bool() {
                Some(true) => TriState::True,
                Some(false) => TriState::False,
                None => decode(input)?,
            }),
            Self::Float | Self::AngleDegrees => V::Float(decode(input)?),
            Self::Rgb if input.is_array() => V::Rgb(decode(input)?),
            Self::Rgb => V::Rgb(rgb_from_packed(packed_color(input, 6)?)),
            Self::Argb if input.is_array() => V::Argb(decode(input)?),
            Self::Argb => V::Argb(argb_from_packed(packed_color(input, 8)?)),
            Self::Integer => V::Integer(decode(input)?),
            Self::MoonPhase => V::MoonPhase(decode(input)?),
            Self::Activity => V::Activity(identifier(&decode::<String>(input)?)?),
            Self::BedRule => V::BedRule(decode(input)?),
            Self::Particle => V::Particle(decode(input)?),
            Self::AmbientParticles => V::AmbientParticles(decode(input)?),
            Self::BackgroundMusic => V::BackgroundMusic(decode(input)?),
            Self::AmbientSounds => V::AmbientSounds(decode(input)?),
            Self::MobSpawnSettings => V::MobSpawnSettings(decode(input)?),
        };
        resolve_identifiers(&mut value)?;
        validate_payload(&value)?;
        Ok(value)
    }

    pub fn encode_value(self, value: &AttributeValue) -> Result<Value, CodecError> {
        use AttributeValue as V;
        if !self.accepts(value) {
            return Err(CodecError::new(format!(
                "wrong value type for {}",
                self.key()
            )));
        }
        validate_payload(value)?;
        match value {
            V::Boolean(value) => encode(value),
            V::TriState(TriState::True) => Ok(Value::Bool(true)),
            V::TriState(TriState::False) => Ok(Value::Bool(false)),
            V::TriState(TriState::Default) => encode("default"),
            V::Float(value) if !value.is_finite() => {
                Err(CodecError::new("non-finite float in JSON"))
            }
            V::Float(value) => encode(value),
            V::Rgb([red, green, blue]) => encode(format!(
                "#{:06x}",
                pack_argb([*red, *green, *blue, 1.0]) & 0xffffff
            )),
            V::Argb(value) => encode(format!("#{:08x}", pack_argb(*value))),
            V::Integer(value) => encode(value),
            V::MoonPhase(value) => encode(value),
            V::Activity(value) => encode(identifier(value)?),
            V::BedRule(value) => encode(value),
            V::Particle(value) => encode(value),
            V::AmbientParticles(value) => encode(value),
            V::BackgroundMusic(value) => encode(value),
            V::AmbientSounds(value) => encode(value),
            V::MobSpawnSettings(value) => encode(value),
        }
    }
}

fn resolve_identifiers(value: &mut AttributeValue) -> Result<(), CodecError> {
    use super::SoundEvent;

    fn sound_id(sound: &mut SoundEvent) -> &mut String {
        match sound {
            SoundEvent::Reference(id) | SoundEvent::Direct { sound_id: id, .. } => id,
        }
    }

    let normalize = |id: &mut String| -> Result<(), CodecError> {
        *id = identifier(id)?;
        Ok(())
    };
    match value {
        AttributeValue::Particle(particle) => normalize(&mut particle.particle_type)?,
        AttributeValue::AmbientParticles(particles) => {
            for particle in particles {
                normalize(&mut particle.particle.particle_type)?;
            }
        }
        AttributeValue::AmbientSounds(sounds) => {
            if let Some(sound) = &mut sounds.r#loop {
                normalize(sound_id(sound))?;
            }
            if let Some(mood) = &mut sounds.mood {
                normalize(sound_id(&mut mood.sound))?;
            }
            for addition in &mut sounds.additions {
                normalize(sound_id(&mut addition.sound))?;
            }
        }
        AttributeValue::BackgroundMusic(music) => {
            for track in [
                &mut music.default_music,
                &mut music.creative_music,
                &mut music.underwater_music,
            ]
            .into_iter()
            .flatten()
            {
                normalize(sound_id(&mut track.sound))?;
            }
        }
        AttributeValue::MobSpawnSettings(settings) => {
            for group in settings.spawns_by_category.values_mut() {
                for spawn in group {
                    normalize(&mut spawn.entity_type)?;
                }
            }
            for (key, cost) in std::mem::take(&mut settings.spawn_costs) {
                let key = identifier(&key)?;
                if settings.spawn_costs.insert(key.clone(), cost).is_some() {
                    return Err(CodecError::new(format!("duplicate spawn cost for {key}")));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_payload(value: &AttributeValue) -> Result<(), CodecError> {
    match value {
        AttributeValue::AmbientParticles(items) => {
            for particle in items {
                unit_float(particle.probability)?;
            }
        }
        AttributeValue::BackgroundMusic(music) => {
            for track in [
                &music.default_music,
                &music.creative_music,
                &music.underwater_music,
            ]
            .into_iter()
            .flatten()
            {
                non_negative_int(track.min_delay)?;
                non_negative_int(track.max_delay)?;
            }
        }
        AttributeValue::MobSpawnSettings(settings) => {
            for group in settings.spawns_by_category.values() {
                for spawn in group {
                    non_negative_int(spawn.weight)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

impl EnvironmentAttribute {
    pub fn decode_value(&self, input: &Value) -> Result<AttributeValue, CodecError> {
        let value = self.attribute_type.decode_value(input)?;
        if self.validate_value(&value) {
            Ok(value)
        } else {
            Err(CodecError::new(format!(
                "value is outside the range for {}",
                self.key
            )))
        }
    }

    pub fn encode_value(&self, value: &AttributeValue) -> Result<Value, CodecError> {
        if self.validate_value(value) {
            self.attribute_type.encode_value(value)
        } else {
            Err(CodecError::new(format!("invalid value for {}", self.key)))
        }
    }
}

#[derive(serde::Deserialize)]
struct AlphaObject {
    value: f32,
    #[serde(default = "opaque_alpha")]
    alpha: f32,
}

fn opaque_alpha() -> f32 {
    1.0
}

impl AttributeModifier {
    pub fn decode_argument(
        self,
        attribute: &EnvironmentAttribute,
        input: &Value,
    ) -> Result<ModifierArgument, CodecError> {
        let kind = self
            .argument_type(attribute.attribute_type)
            .ok_or_else(|| {
                CodecError::new(format!(
                    "modifier {} is invalid for {}",
                    self.as_str(),
                    attribute.key
                ))
            })?;
        match kind {
            ArgumentType::Value(_)
                if matches!(self, Self::Override | Self::Append | Self::Overlay) =>
            {
                Ok(ModifierArgument::Value(attribute.decode_value(input)?))
            }
            ArgumentType::Value(kind) => Ok(ModifierArgument::Value(kind.decode_value(input)?)),
            ArgumentType::FloatWithAlpha => {
                let argument = if input.is_number() {
                    FloatWithAlpha::new(decode(input)?)
                } else {
                    let AlphaObject { value, alpha } = decode(input)?;
                    FloatWithAlpha { value, alpha }
                };
                unit_float(argument.alpha)?;
                Ok(ModifierArgument::FloatWithAlpha(argument))
            }
            ArgumentType::BlendToGray => {
                let argument: super::modifier::BlendToGray = decode(input)?;
                unit_float(argument.brightness)?;
                unit_float(argument.factor)?;
                Ok(ModifierArgument::BlendToGray(argument))
            }
        }
    }

    pub fn encode_argument(
        self,
        attribute: &EnvironmentAttribute,
        argument: &ModifierArgument,
    ) -> Result<Value, CodecError> {
        let kind = self
            .argument_type(attribute.attribute_type)
            .ok_or_else(|| {
                CodecError::new(format!(
                    "modifier {} is invalid for {}",
                    self.as_str(),
                    attribute.key
                ))
            })?;
        match (kind, argument) {
            (ArgumentType::Value(_), ModifierArgument::Value(value))
                if matches!(self, Self::Override | Self::Append | Self::Overlay) =>
            {
                attribute.encode_value(value)
            }
            (ArgumentType::Value(kind), ModifierArgument::Value(value)) => kind.encode_value(value),
            (ArgumentType::FloatWithAlpha, ModifierArgument::FloatWithAlpha(argument)) => {
                unit_float(argument.alpha)?;
                if !argument.value.is_finite() {
                    return Err(CodecError::new("non-finite float in JSON"));
                }
                if argument.alpha == 1.0 {
                    encode(argument.value)
                } else {
                    Ok(json!({"value": argument.value, "alpha": argument.alpha}))
                }
            }
            (ArgumentType::BlendToGray, ModifierArgument::BlendToGray(argument)) => {
                unit_float(argument.brightness)?;
                unit_float(argument.factor)?;
                encode(argument)
            }
            _ => Err(CodecError::new(format!(
                "wrong argument type for {}",
                attribute.key
            ))),
        }
    }
}

impl Entry {
    pub fn from_json(
        attribute: &'static EnvironmentAttribute,
        input: &Value,
    ) -> Result<Self, CodecError> {
        match attribute.decode_value(input) {
            Ok(value) => Self::new(
                attribute,
                OperationId::Override,
                ModifierArgument::Value(value),
            ),
            Err(value_error) => {
                let Some(modifier) = input.get("modifier") else {
                    return Err(value_error);
                };
                let modifier = modifier
                    .as_str()
                    .and_then(OperationId::by_name)
                    .ok_or_else(|| CodecError::new("unknown modifier ID"))?;
                let argument = input
                    .get("argument")
                    .ok_or_else(|| CodecError::new("missing modifier argument"))?;
                Self::new(
                    attribute,
                    modifier,
                    modifier.decode_argument(attribute, argument)?,
                )
            }
        }
    }

    pub fn to_json(&self) -> Result<Value, CodecError> {
        let modifier = self.modifier();
        let argument = modifier.encode_argument(self.attribute(), self.argument())?;
        if modifier == OperationId::Override {
            Ok(argument)
        } else {
            Ok(json!({"modifier": modifier.as_str(), "argument": argument}))
        }
    }
}

impl EnvironmentAttributeMap {
    pub fn from_json(input: &Value) -> Result<Self, CodecError> {
        let object = input
            .as_object()
            .ok_or_else(|| CodecError::new("expected an attribute map"))?;
        let mut builder = Self::builder();
        for (key, value) in object {
            let attribute = EnvironmentAttributes::get(key)
                .ok_or_else(|| CodecError::new(format!("unknown environment attribute {key}")))?;
            let entry = Entry::from_json(attribute, value)
                .map_err(|error| CodecError::new(format!("{key}: {error}")))?;
            builder.insert(entry);
        }
        Ok(builder.build())
    }

    pub fn to_json(&self) -> Result<Value, CodecError> {
        let entries: Result<Map<String, Value>, CodecError> = self
            .entries()
            .map(|entry| Ok((entry.attribute().key.into(), entry.to_json()?)))
            .collect();
        Ok(Value::Object(entries?))
    }

    pub fn from_network_json(input: &Value) -> Result<Self, CodecError> {
        Ok(Self::from_json(input)?.filter_syncable())
    }

    pub fn to_network_json(&self) -> Result<Value, CodecError> {
        self.filter_syncable().to_json()
    }

    pub fn from_positional_json(input: &Value) -> Result<Self, CodecError> {
        let map = Self::from_json(input)?;
        map.validate_positional()?;
        Ok(map)
    }

    pub fn to_positional_json(&self) -> Result<Value, CodecError> {
        self.validate_positional()?;
        self.to_json()
    }
}
