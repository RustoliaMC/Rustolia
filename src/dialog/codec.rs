use crate::{
    chat::{ClickEvent, Component, ComponentSerialization, Style},
    components::{ComponentValueCodec, predicates::HolderSet},
    nbt::{Compound, Tag},
};
use serde_json::Value;
use std::io;

pub(super) type Result<T> = io::Result<T>;

pub(super) fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(super) trait Codec: Sized {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self>;
    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded>;
}

macro_rules! data_codec {
    ($($ty:ty),+ $(,)?) => {$(
        impl $ty {
            pub fn from_json(value: &serde_json::Value) -> std::io::Result<Self> {
                Self::from_json_with(value, &crate::components::NbtValues)
            }

            pub fn from_nbt(value: &crate::nbt::Tag) -> std::io::Result<Self> {
                Self::from_nbt_with(value, &crate::components::NbtValues)
            }

            pub fn to_json(&self) -> std::io::Result<serde_json::Value> {
                self.to_json_with(&crate::components::NbtValues)
            }

            pub fn to_nbt(&self) -> std::io::Result<crate::nbt::Tag> {
                self.to_nbt_with(&crate::components::NbtValues)
            }

            pub fn from_json_with(
                value: &serde_json::Value,
                registry: &impl crate::components::ComponentValueCodec,
            ) -> std::io::Result<Self> {
                <Self as Codec>::decode(Source::Json(value), registry)
            }

            pub fn from_nbt_with(
                value: &crate::nbt::Tag,
                registry: &impl crate::components::ComponentValueCodec,
            ) -> std::io::Result<Self> {
                <Self as Codec>::decode(Source::Nbt(value), registry)
            }

            pub fn to_json_with(
                &self,
                registry: &impl crate::components::ComponentValueCodec,
            ) -> std::io::Result<serde_json::Value> {
                Ok(self.encode(Ops::Json, registry)?.into_json())
            }

            pub fn to_nbt_with(
                &self,
                registry: &impl crate::components::ComponentValueCodec,
            ) -> std::io::Result<crate::nbt::Tag> {
                Ok(self.encode(Ops::Nbt, registry)?.into_nbt())
            }
        }
    )+};
}

#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Json(&'a Value),
    Nbt(&'a Tag),
}

impl<'a> Source<'a> {
    pub fn ops(self) -> Ops {
        match self {
            Self::Json(_) => Ops::Json,
            Self::Nbt(_) => Ops::Nbt,
        }
    }

    pub fn to_owned(self) -> Encoded {
        match self {
            Self::Json(value) => Encoded::Json(value.clone()),
            Self::Nbt(value) => Encoded::Nbt(value.clone()),
        }
    }

    pub fn object(self) -> Result<Fields<'a>> {
        match self {
            Self::Json(Value::Object(_)) | Self::Nbt(Tag::Compound(_)) => Ok(Fields(self)),
            _ => Err(invalid("expected an object")),
        }
    }

    pub fn list(self) -> Result<Vec<Self>> {
        match self {
            Self::Json(Value::Array(list)) => Ok(list.iter().map(Self::Json).collect()),
            Self::Nbt(Tag::List(list)) => Ok(list.iter().map(Self::Nbt).collect()),
            // Primitive arrays cannot contain any of the dialog list element types.
            Self::Nbt(Tag::ByteArray(v)) if v.is_empty() => Ok(Vec::new()),
            Self::Nbt(Tag::IntArray(v)) if v.is_empty() => Ok(Vec::new()),
            Self::Nbt(Tag::LongArray(v)) if v.is_empty() => Ok(Vec::new()),
            _ => Err(invalid("expected a list")),
        }
    }

    pub fn string(self) -> Result<String> {
        match self {
            Self::Json(Value::String(v)) => Ok(v.clone()),
            Self::Nbt(Tag::String(v)) => String::from_utf16(v.as_utf16()).map_err(invalid),
            _ => Err(invalid("expected a string")),
        }
    }

    pub fn id(self) -> Result<String> {
        identifier(&self.string()?)
    }

    pub fn int(self) -> Result<i32> {
        match self {
            Self::Json(Value::Number(v)) => Ok(json_int(v)),
            Self::Nbt(Tag::Byte(v)) => Ok(i32::from(*v)),
            Self::Nbt(Tag::Short(v)) => Ok(i32::from(*v)),
            Self::Nbt(Tag::Int(v)) => Ok(*v),
            Self::Nbt(Tag::Long(v)) => Ok(*v as i32),
            Self::Nbt(Tag::Float(v)) => Ok(f32::from_bits(*v) as i32),
            Self::Nbt(Tag::Double(v)) => Ok(f64::from_bits(*v) as i32),
            _ => Err(invalid("expected a number")),
        }
    }

    pub fn float(self) -> Result<f32> {
        match self {
            Self::Json(Value::Number(v)) => v.to_string().parse().map_err(invalid),
            Self::Nbt(Tag::Byte(v)) => Ok(f32::from(*v)),
            Self::Nbt(Tag::Short(v)) => Ok(f32::from(*v)),
            Self::Nbt(Tag::Int(v)) => Ok(*v as f32),
            Self::Nbt(Tag::Long(v)) => Ok(*v as f32),
            Self::Nbt(Tag::Float(v)) => Ok(f32::from_bits(*v)),
            Self::Nbt(Tag::Double(v)) => Ok(f64::from_bits(*v) as f32),
            _ => Err(invalid("expected a number")),
        }
    }

    pub fn boolean(self) -> Result<bool> {
        match self {
            Self::Json(Value::Bool(v)) => Ok(*v),
            Self::Nbt(Tag::Double(v)) => Ok(f64::from_bits(*v) != 0.0),
            Self::Nbt(_) => Ok(self.float()? != 0.0),
            _ => Err(invalid("expected a boolean")),
        }
    }

    pub fn component(self) -> Result<Component> {
        match self {
            Self::Json(value) => ComponentSerialization::from_json(value),
            Self::Nbt(value) => ComponentSerialization::from_nbt(value),
        }
        .map_err(invalid)
    }

    pub fn dynamic_compound(self) -> Result<Compound> {
        self.object()?;
        if let Self::Nbt(Tag::Compound(value)) = self {
            return Ok(value.clone());
        }
        let mut event = Ops::Json.object();
        event.put("action", Ops::Json.string("custom"));
        event.put("id", Ops::Json.string("minecraft:dialog"));
        if let Self::Json(value) = self {
            event.put("payload", Encoded::Json(value.clone()));
        }
        match decode_click(event.finish().source())? {
            ClickEvent::Custom {
                payload: Some(Tag::Compound(value)),
                ..
            } => Ok(value),
            _ => Err(invalid("expected a compound")),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Fields<'a>(Source<'a>);

impl<'a> Fields<'a> {
    pub fn get(self, key: &str) -> Option<Source<'a>> {
        match self.0 {
            Source::Json(value) => value.get(key).filter(|v| !v.is_null()).map(Source::Json),
            Source::Nbt(Tag::Compound(value)) => value.get(key).map(Source::Nbt),
            _ => unreachable!(),
        }
    }

    pub fn require(self, key: &str) -> Result<Source<'a>> {
        self.get(key)
            .ok_or_else(|| invalid(format!("missing field {key}")))
    }

    pub fn opt<T>(
        self,
        key: &str,
        read: impl FnOnce(Source<'a>) -> Result<T>,
    ) -> Result<Option<T>> {
        self.get(key).map(read).transpose()
    }

    pub fn default<T>(
        self,
        key: &str,
        default: T,
        read: impl FnOnce(Source<'a>) -> Result<T>,
    ) -> Result<T> {
        Ok(self.opt(key, read)?.unwrap_or(default))
    }

    pub fn bounded(self, key: &str, default: i32, max: i32) -> Result<i32> {
        self.default(key, default, |v| bounded(key, v.int()?, max))
    }
}

pub(super) fn bounded(key: &str, value: i32, max: i32) -> Result<i32> {
    if (1..=max).contains(&value) {
        Ok(value)
    } else {
        Err(invalid(format!("{key} must be in 1..={max}, got {value}")))
    }
}

pub(super) fn identifier(value: &str) -> Result<String> {
    match HolderSet::from_json(&Value::String(value.to_owned()))? {
        HolderSet::Direct(mut values) => Ok(values.remove(0)),
        HolderSet::Tag(_) => Err(invalid("expected an identifier")),
    }
}

pub(super) fn tag_id(value: &str) -> Result<String> {
    match HolderSet::from_json(&Value::String(format!("#{value}")))? {
        HolderSet::Tag(id) => Ok(id),
        HolderSet::Direct(_) => unreachable!(),
    }
}

// Gson's Number.intValue truncates the exact decimal and keeps its low 32 bits.
fn json_int(value: &serde_json::Number) -> i32 {
    if let Some(value) = value.as_i64() {
        return value as i32;
    }
    let spelling = value.to_string();
    let (mantissa, exponent) = spelling.split_once(['e', 'E']).unwrap_or((&spelling, "0"));
    let exponent = exponent.parse::<i64>().unwrap_or_else(|_| {
        if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    });
    let unsigned = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let whole = unsigned
        .split_once('.')
        .map_or(unsigned, |(whole, _)| whole);
    let places = (whole.len() as i64).saturating_add(exponent).max(0) as usize;
    let digits = unsigned.bytes().filter(u8::is_ascii_digit);
    let mut count = 0;
    let mut result = 0i32;
    for digit in digits.take(places) {
        result = result
            .wrapping_mul(10)
            .wrapping_add(i32::from(digit - b'0'));
        count += 1;
    }
    let zeros = places - count;
    if zeros >= 32 {
        return 0;
    }
    result = result.wrapping_mul(10i32.wrapping_pow(zeros as u32));
    if mantissa.starts_with('-') {
        result.wrapping_neg()
    } else {
        result
    }
}

#[derive(Clone, Copy)]
pub(super) enum Ops {
    Json,
    Nbt,
}

pub(super) enum Encoded {
    Json(Value),
    Nbt(Tag),
}

impl Encoded {
    pub fn source(&self) -> Source<'_> {
        match self {
            Self::Json(v) => Source::Json(v),
            Self::Nbt(v) => Source::Nbt(v),
        }
    }

    pub fn into_json(self) -> Value {
        match self {
            Self::Json(v) => v,
            _ => unreachable!(),
        }
    }

    pub fn into_nbt(self) -> Tag {
        match self {
            Self::Nbt(v) => v,
            _ => unreachable!(),
        }
    }

    pub fn field(self, key: &str) -> Result<Self> {
        match self {
            Self::Json(Value::Object(mut fields)) => fields.remove(key).map(Self::Json),
            Self::Nbt(Tag::Compound(mut fields)) => fields.remove(key).map(Self::Nbt),
            _ => None,
        }
        .ok_or_else(|| invalid(format!("missing encoded field {key}")))
    }
}

impl Ops {
    pub fn object(self) -> Object {
        Object(match self {
            Self::Json => Encoded::Json(Value::Object(Default::default())),
            Self::Nbt => Encoded::Nbt(Tag::Compound(Compound::new())),
        })
    }

    pub fn string(self, value: &str) -> Encoded {
        match self {
            Self::Json => Encoded::Json(value.into()),
            Self::Nbt => Encoded::Nbt(Tag::String(value.into())),
        }
    }

    pub fn int(self, value: i32) -> Encoded {
        match self {
            Self::Json => Encoded::Json(value.into()),
            Self::Nbt => Encoded::Nbt(Tag::Int(value)),
        }
    }

    pub fn float(self, value: f32) -> Result<Encoded> {
        match self {
            Self::Json if value.is_finite() => Ok(Encoded::Json(value.into())),
            Self::Json => Err(invalid("non-finite float cannot be represented in JSON")),
            Self::Nbt => Ok(Encoded::Nbt(float_tag(value))),
        }
    }

    pub fn boolean(self, value: bool) -> Encoded {
        match self {
            Self::Json => Encoded::Json(value.into()),
            Self::Nbt => Encoded::Nbt(Tag::Byte(value.into())),
        }
    }

    pub fn list(self, values: Vec<Encoded>) -> Encoded {
        match self {
            Self::Json => Encoded::Json(Value::Array(
                values.into_iter().map(Encoded::into_json).collect(),
            )),
            Self::Nbt => Encoded::Nbt(Tag::List(
                values.into_iter().map(Encoded::into_nbt).collect(),
            )),
        }
    }

    pub fn compact_list(self, mut values: Vec<Encoded>) -> Encoded {
        if values.len() == 1 {
            values.pop().unwrap()
        } else {
            self.list(values)
        }
    }

    pub fn component(self, value: &Component) -> Result<Encoded> {
        match self {
            Self::Json => ComponentSerialization::to_json(value).map(Encoded::Json),
            Self::Nbt => ComponentSerialization::to_nbt(value).map(Encoded::Nbt),
        }
        .map_err(invalid)
    }

    pub fn dynamic_compound(self, value: Compound) -> Result<Encoded> {
        if let Self::Nbt = self {
            return Ok(Encoded::Nbt(Tag::Compound(value)));
        }
        encode_click(
            self,
            ClickEvent::Custom {
                id: "minecraft:dialog".to_owned(),
                payload: Some(Tag::Compound(value)),
            },
        )?
        .field("payload")
    }
}

pub(super) struct Object(Encoded);

impl Object {
    pub fn from_encoded(value: Encoded) -> Self {
        Self(value)
    }

    pub fn put(&mut self, key: &str, value: Encoded) {
        match &mut self.0 {
            Encoded::Json(Value::Object(fields)) => {
                fields.insert(key.to_owned(), value.into_json());
            }
            Encoded::Nbt(Tag::Compound(fields)) => {
                fields.insert(key, value.into_nbt());
            }
            _ => unreachable!(),
        }
    }

    pub fn remove(&mut self, key: &str) {
        match &mut self.0 {
            Encoded::Json(Value::Object(fields)) => {
                fields.remove(key);
            }
            Encoded::Nbt(Tag::Compound(fields)) => {
                fields.remove(key);
            }
            _ => unreachable!(),
        }
    }

    pub fn nondefault<T: PartialEq>(
        &mut self,
        key: &str,
        value: T,
        default: T,
        write: impl FnOnce(T) -> Encoded,
    ) {
        if value != default {
            self.put(key, write(value));
        }
    }

    pub fn finish(self) -> Encoded {
        self.0
    }
}

// Chat's click-event codec is exposed through ComponentSerialization.
pub(super) fn decode_click(value: Source<'_>) -> Result<ClickEvent> {
    let ops = value.ops();
    let mut fields = ops.object();
    fields.put("text", ops.string(""));
    fields.put("click_event", value.to_owned());
    let mut component = fields.finish().source().component()?;
    component
        .style
        .click_event
        .take()
        .ok_or_else(|| invalid("missing click event"))
}

pub(super) fn float_tag(value: f32) -> Tag {
    if value == 0.0 {
        Tag::Float(0)
    } else if value.is_nan() {
        Tag::Float(f32::NAN.to_bits())
    } else {
        Tag::Float(value.to_bits())
    }
}

pub(super) fn encode_click(ops: Ops, event: ClickEvent) -> Result<Encoded> {
    let component = Component::empty().with_style(Style {
        click_event: Some(event),
        ..Style::EMPTY
    });
    ops.component(&component)?.field("click_event")
}
