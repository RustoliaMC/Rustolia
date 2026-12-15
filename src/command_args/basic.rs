//! Scalar, NBT and chat arguments.

use super::{Argument, Reader, Result};
use crate::{
    chat::{
        Component, ComponentSerialization, ResolutionContext, Style,
        numbers::{NumberFormat, NumberFormatTypes},
    },
    nbt::{Compound, Tag, snbt},
    registry::RegistrySnapshot,
};

pub struct AngleArgument;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SingleAngle {
    pub value: f32,
    pub relative: bool,
}

impl SingleAngle {
    pub fn resolve(self, yaw: f32) -> f32 {
        let angle = if self.relative {
            self.value + yaw
        } else {
            self.value
        };
        let wrapped = angle % 360.0;
        if wrapped >= 180.0 {
            wrapped - 360.0
        } else if wrapped < -180.0 {
            wrapped + 360.0
        } else {
            wrapped
        }
    }
}

impl Argument for AngleArgument {
    type Output = SingleAngle;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<SingleAngle> {
        if reader.peek().is_none() {
            return Err(reader.error("argument.angle.incomplete", vec![]));
        }
        let relative = reader.eat('~');
        let value = if matches!(reader.peek(), None | Some(' ')) {
            0.0
        } else {
            reader.read_float()?
        };
        if !value.is_finite() {
            return Err(reader.error("argument.angle.invalid", vec![]));
        }
        Ok(SingleAngle { value, relative })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    Feet,
    Eyes,
}

impl Anchor {
    pub fn apply(self, mut position: [f64; 3], eye_height: Option<f64>) -> [f64; 3] {
        if self == Self::Eyes {
            position[1] += eye_height.unwrap_or(0.0);
        }
        position
    }
}

pub struct EntityAnchorArgument;

impl Argument for EntityAnchorArgument {
    type Output = Anchor;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Anchor> {
        let start = reader.offset();
        let name = reader.read_unquoted();
        match name {
            "feet" => Ok(Anchor::Feet),
            "eyes" => Ok(Anchor::Eyes),
            _ => {
                reader.reset(start);
                Err(reader.error("argument.anchor.invalid", vec![name.into()]))
            }
        }
    }
}

pub struct HexColorArgument;

impl Argument for HexColorArgument {
    type Output = i32;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<i32> {
        let text = reader.read_unquoted();
        let (width, scale) = match text.len() {
            3 => (1, 17),
            6 => (2, 1),
            _ => return Err(reader.error("argument.hexcolor.invalid", vec![text.into()])),
        };
        let mut color = 255i32;
        for channel in text.as_bytes().chunks_exact(width) {
            let channel = std::str::from_utf8(channel).expect("unquoted token is ASCII");
            let value = i32::from_str_radix(channel, 16).map_err(|_| {
                reader.error(
                    "reader.dispatcher_parse",
                    vec![format!(
                        "Error at index {} in: \"{channel}\"",
                        if channel.starts_with(['+', '-']) {
                            1
                        } else {
                            channel.bytes().take_while(u8::is_ascii_hexdigit).count()
                        }
                    )],
                )
            })?;
            color = (color << 8) | ((value * scale) & 255);
        }
        Ok(color)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TimeArgument {
    pub minimum: i32,
}

impl Argument for TimeArgument {
    type Output = i32;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<i32> {
        let value = reader.read_float()?;
        let factor = match reader.read_unquoted() {
            "d" => 24000.0,
            "s" => 20.0,
            "t" | "" => 1.0,
            _ => return Err(reader.error("argument.time.invalid_unit", vec![])),
        };
        let ticks = (f64::from(value * factor) + 0.5).floor() as i32;
        if ticks < self.minimum {
            return Err(reader.error(
                "argument.time.tick_count_too_low",
                vec![self.minimum.to_string(), ticks.to_string()],
            ));
        }
        Ok(ticks)
    }
}

impl TimeArgument {
    pub fn suggest_units<'a>(
        &self,
        reader: &mut Reader<'a>,
    ) -> Result<impl Iterator<Item = &'static str> + use<'a>> {
        reader.read_float()?;
        let prefix = reader.remaining();
        Ok(["d", "s", "t"]
            .into_iter()
            .filter(move |unit| unit.starts_with(prefix) && *unit != prefix))
    }
}

pub struct UuidArgument;

impl Argument for UuidArgument {
    type Output = [u8; 16];

    fn parse(&self, reader: &mut Reader<'_>) -> Result<[u8; 16]> {
        let start = reader.offset();
        let raw = reader.take_while(|ch| ch == '-' || ch.is_ascii_hexdigit());
        java_uuid(raw).ok_or_else(|| {
            reader.reset(start);
            reader.error("argument.uuid.invalid", vec![])
        })
    }
}

pub(crate) fn java_uuid(raw: &str) -> Option<[u8; 16]> {
    if raw.len() > 36 {
        return None;
    }
    let mut parts = raw.split('-');
    let mut value = 0u128;
    for bits in [32, 16, 16, 16, 48] {
        let part = u64::from_str_radix(parts.next()?, 16).ok()?;
        value = (value << bits) | u128::from(part & ((1u64 << bits) - 1));
    }
    parts.next().is_none().then_some(value.to_be_bytes())
}

pub struct NbtTagArgument;
pub struct CompoundTagArgument;

impl Argument for NbtTagArgument {
    type Output = Tag;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Tag> {
        let input = reader.remaining();
        let (value, rest) = snbt::prefix(input)
            .map_err(|error| reader.error("argument.nbt.invalid", vec![error.to_string()]))?;
        reader.reset(reader.offset() + input.len() - rest.len());
        Ok(value)
    }
}

impl Argument for CompoundTagArgument {
    type Output = Compound;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Compound> {
        match NbtTagArgument.parse(reader)? {
            Tag::Compound(value) => Ok(value),
            _ => Err(reader.error("argument.nbt.expected.compound", vec![])),
        }
    }
}

pub struct ComponentArgument<'a> {
    pub registry: Option<&'a RegistrySnapshot>,
}

impl Argument for ComponentArgument<'_> {
    type Output = Component;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Component> {
        let start = reader.offset();
        let value = NbtTagArgument.parse(reader)?;
        let component = ComponentSerialization::from_nbt(&value).and_then(|component| {
            if let Some(registry) = self.registry {
                ComponentSerialization::validate_registries(&component, registry)?;
            }
            Ok(component)
        });
        component.map_err(|error| {
            reader.reset(start);
            reader.error("argument.component.invalid", vec![error.to_string()])
        })
    }
}

impl ComponentArgument<'_> {
    pub fn resolve(
        component: &Component,
        context: &mut ResolutionContext<'_>,
    ) -> std::io::Result<Component> {
        context.resolve(component)
    }
}

pub struct StyleArgument<'a> {
    pub registry: Option<&'a RegistrySnapshot>,
}

impl Argument for StyleArgument<'_> {
    type Output = Style;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Style> {
        let start = reader.offset();
        let value = NbtTagArgument.parse(reader)?;
        let Tag::Compound(mut fields) = value else {
            reader.reset(start);
            return Err(reader.error(
                "argument.style.invalid",
                vec![format!(
                    "Not a map: {}",
                    snbt::pretty(&value).unwrap_or_else(|_| format!("{value:?}"))
                )],
            ));
        };
        // The styled number format uses the same flattened Style codec.
        fields.insert("type", Tag::String("styled".into()));
        let style = NumberFormatTypes::from_nbt(&Tag::Compound(fields)).and_then(|format| {
            let NumberFormat::Styled(style) = format else {
                unreachable!("styled number format discriminator")
            };
            if let Some(registry) = self.registry {
                let component = Component::empty().with_style(style.0.clone());
                ComponentSerialization::validate_registries(&component, registry)?;
            }
            Ok(style.0)
        });
        style.map_err(|error| {
            reader.reset(start);
            reader.error("argument.style.invalid", vec![error.to_string()])
        })
    }
}

pub struct StringRepresentableArgument<T: 'static> {
    pub values: &'static [(&'static str, T)],
}

impl<T: Copy> Argument for StringRepresentableArgument<T> {
    type Output = T;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<T> {
        let id = reader.read_unquoted();
        self.values
            .iter()
            .find_map(|(name, value)| (*name == id).then_some(*value))
            .ok_or_else(|| reader.error("argument.enum.invalid", vec![id.into()]))
    }
}

macro_rules! named_argument {
    ($argument:ident, $value:ident, $($name:literal => $variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $value { $($variant),+ }

        pub struct $argument;

        impl $argument {
            pub const VALUES: &'static [(&'static str, $value)] = &[$(($name, $value::$variant)),+];
        }

        impl Argument for $argument {
            type Output = $value;

            fn parse(&self, reader: &mut Reader<'_>) -> Result<$value> {
                StringRepresentableArgument { values: Self::VALUES }.parse(reader)
            }
        }
    };
}

named_argument!(HeightmapTypeArgument, HeightmapType,
    "world_surface" => WorldSurface, "ocean_floor" => OceanFloor,
    "motion_blocking" => MotionBlocking, "motion_blocking_no_leaves" => MotionBlockingNoLeaves,
);
named_argument!(TemplateMirrorArgument, TemplateMirror,
    "none" => None, "left_right" => LeftRight, "front_back" => FrontBack,
);
named_argument!(TemplateRotationArgument, TemplateRotation,
    "none" => None, "clockwise_90" => Clockwise90, "180" => Clockwise180,
    "counterclockwise_90" => Counterclockwise90,
);
named_argument!(SwingAnimationArgument, SwingAnimation,
    "none" => None, "whack" => Whack, "stab" => Stab,
);
