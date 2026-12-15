//! Dialog input controls and slider value handling.

use crate::{
    chat::{Component, TranslationArg},
    components::ComponentValueCodec,
    nbt::Tag,
};

use super::{action::ValueGetter, codec::*, registry::INPUT_CONTROL_TYPE_REGISTRY};

#[derive(Clone, Debug, PartialEq)]
pub enum InputControl {
    Boolean(BooleanInput),
    NumberRange(NumberRangeInput),
    SingleOption(SingleOptionInput),
    Text(TextInput),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BooleanInput {
    pub label: Component,
    pub initial: bool,
    pub on_true: String,
    pub on_false: String,
}

impl BooleanInput {
    pub fn submitted_value(&self, selected: bool) -> BooleanValue<'_> {
        BooleanValue {
            selected,
            template: if selected {
                &self.on_true
            } else {
                &self.on_false
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BooleanValue<'a> {
    selected: bool,
    template: &'a str,
}

impl ValueGetter for BooleanValue<'_> {
    fn as_template_substitution(&self) -> String {
        self.template.to_owned()
    }

    fn as_tag(&self) -> Tag {
        Tag::Byte(self.selected.into())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NumberRangeInput {
    pub width: i32,
    pub label: Component,
    pub label_format: String,
    pub range_info: RangeInfo,
}

impl NumberRangeInput {
    pub const DEFAULT_LABEL_FORMAT: &str = "options.generic_value";

    pub fn compute_label(&self, value: &str) -> Component {
        Component::translatable(
            &self.label_format,
            vec![
                self.label.clone().into(),
                TranslationArg::String(value.to_owned()),
            ],
        )
    }

    pub fn slider_value(&self, position: f64) -> NumberRangeValue {
        NumberRangeValue(self.range_info.compute_scaled_value(position as f32))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberRangeValue(pub f32);

impl ValueGetter for NumberRangeValue {
    fn as_template_substitution(&self) -> String {
        format_range_value(self.0)
    }

    fn as_tag(&self) -> Tag {
        float_tag(self.0)
    }
}

/// The vanilla slider prints integer values directly and uses Java's float spelling otherwise.
pub fn format_range_value(value: f32) -> String {
    let integer = value as i32;
    if integer as f32 == value {
        return integer.to_string();
    }
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN"
        } else if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_owned();
    }
    let magnitude = f64::from(value.abs());
    let mut decimal = String::new();
    // Java considers both one- and two-digit decimals when one digit
    // suffices, and otherwise selects the shortest decimal rounding to value.
    for precision in 1..=8 {
        let nearest = format!("{magnitude:.precision$e}");
        if nearest.parse::<f32>().ok() == Some(value.abs()) {
            decimal = nearest;
            break;
        }
        let (mantissa, exponent) = nearest.split_once('e').unwrap();
        let coefficient: i32 = mantissa.replace('.', "").parse().unwrap();
        let scale = exponent.parse::<i32>().unwrap() - precision as i32;
        // At a binary power the rounding interval is asymmetric, so the
        // adjacent decimal can round to value even when the nearest does not.
        let adjacent = if nearest.parse::<f64>().unwrap() < magnitude {
            coefficient + 1
        } else {
            coefficient - 1
        };
        let adjusted = format!("{adjacent}e{scale}");
        if adjusted.parse::<f32>().ok() == Some(value.abs()) {
            decimal = adjusted;
            break;
        }
    }
    let (mantissa, exponent) = decimal
        .split_once('e')
        .expect("nine digits identify an f32");
    let mut digits = mantissa.replace('.', "");
    let places =
        exponent.parse::<i32>().unwrap() + mantissa.split('.').next().unwrap().len() as i32;
    while digits.ends_with('0') {
        digits.pop();
    }

    let sign = if value.is_sign_negative() { "-" } else { "" };
    match places {
        -2..=0 => format!("{sign}0.{}{digits}", "0".repeat((-places) as usize)),
        1..=7 => {
            let places = places as usize;
            if places < digits.len() {
                format!("{sign}{}.{}", &digits[..places], &digits[places..])
            } else {
                format!("{sign}{digits}{}.0", "0".repeat(places - digits.len()))
            }
        }
        _ => {
            let (leading, fraction) = digits.split_at(1);
            let fraction = if fraction.is_empty() { "0" } else { fraction };
            format!("{sign}{leading}.{fraction}E{}", places - 1)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeInfo {
    pub start: f32,
    pub end: f32,
    pub initial: Option<f32>,
    pub step: Option<f32>,
}

impl RangeInfo {
    fn write_fields(self, fields: &mut Object, ops: Ops) -> Result<()> {
        let range = self.validate()?;
        fields.put("start", ops.float(range.start)?);
        fields.put("end", ops.float(range.end)?);
        for (key, value) in [("initial", range.initial), ("step", range.step)] {
            if let Some(value) = value {
                fields.put(key, ops.float(value)?);
            }
        }
        Ok(())
    }

    fn validate(self) -> Result<Self> {
        if self
            .step
            .is_some_and(|step| !(step > 0.0 && step.is_finite()))
        {
            return Err(invalid("step must be positive and finite"));
        }
        if let Some(initial) = self.initial
            && !self.start.is_nan()
            && !self.end.is_nan()
            && (initial < self.start.min(self.end) || initial > self.start.max(self.end))
        {
            return Err(invalid("initial value is outside of range"));
        }
        Ok(self)
    }

    fn initial_scaled_value(self) -> f32 {
        self.initial
            .unwrap_or_else(|| (self.start + self.end) / 2.0)
    }

    fn scaled_value_to_slider(self, value: f32) -> f32 {
        if self.start == self.end {
            0.5
        } else {
            (value - self.start) / (self.end - self.start)
        }
    }

    pub fn initial_slider_value(self) -> f32 {
        self.scaled_value_to_slider(self.initial_scaled_value())
    }

    pub fn compute_scaled_value(self, slider_value: f32) -> f32 {
        let scaled = self.start + slider_value * (self.end - self.start);
        let Some(step) = self.step else { return scaled };
        let initial = self.initial_scaled_value();
        let ratio = (scaled - initial) / step;
        let steps = (f64::from(ratio) + 0.5).floor() as i32;
        let result = initial + steps as f32 * step;
        let position = self.scaled_value_to_slider(result);
        if position < 0.0 || position > 1.0 {
            initial + (steps - steps.signum()) as f32 * step
        } else {
            result
        }
    }
}

impl Codec for RangeInfo {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        Self {
            start: fields.require("start")?.float()?,
            end: fields.require("end")?.float()?,
            initial: fields.opt("initial", Source::float)?,
            step: fields.opt("step", Source::float)?,
        }
        .validate()
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        self.write_fields(&mut fields, ops)?;
        Ok(fields.finish())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingleOptionInput {
    pub width: i32,
    pub entries: Vec<Entry>,
    pub label: Component,
    pub label_visible: bool,
}

impl SingleOptionInput {
    pub fn initial(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.initial)
    }

    fn validate(&self) -> Result<()> {
        if self.entries.is_empty() {
            return Err(invalid("options must not be empty"));
        }
        if self.entries.iter().filter(|entry| entry.initial).count() > 1 {
            return Err(invalid("Multiple initial values"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub display: Option<Component>,
    pub initial: bool,
}

impl Entry {
    pub fn display_or_default(&self) -> Component {
        self.display
            .clone()
            .unwrap_or_else(|| Component::literal(&self.id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInput {
    pub width: i32,
    pub label: Component,
    pub label_visible: bool,
    pub initial: String,
    pub max_length: i32,
    pub multiline: Option<MultilineOptions>,
}

impl TextInput {
    fn validate(&self) -> Result<()> {
        bounded("max_length", self.max_length, i32::MAX)?;
        if self.initial.encode_utf16().count() > self.max_length as usize {
            return Err(invalid("Default text length exceeds allowed size"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MultilineOptions {
    pub max_lines: Option<i32>,
    pub height: Option<i32>,
}

impl MultilineOptions {
    pub const MAX_HEIGHT: i32 = 512;
}

pub struct InputControlTypes;

impl InputControlTypes {
    pub const REGISTRY: &str = INPUT_CONTROL_TYPE_REGISTRY;
    pub const IDS: [&str; 4] = [
        "minecraft:boolean",
        "minecraft:number_range",
        "minecraft:single_option",
        "minecraft:text",
    ];
}

impl Codec for InputControl {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        let kind = fields.require("type")?.id()?;
        let label = fields.require("label")?.component()?;
        Ok(match kind.as_str() {
            "minecraft:boolean" => Self::Boolean(BooleanInput {
                label,
                initial: fields.default("initial", false, Source::boolean)?,
                on_true: fields.default("on_true", "true".to_owned(), Source::string)?,
                on_false: fields.default("on_false", "false".to_owned(), Source::string)?,
            }),
            "minecraft:number_range" => Self::NumberRange(NumberRangeInput {
                width: fields.bounded("width", 200, 1024)?,
                label,
                label_format: fields.default(
                    "label_format",
                    NumberRangeInput::DEFAULT_LABEL_FORMAT.to_owned(),
                    Source::string,
                )?,
                range_info: RangeInfo::decode(value, registry)?,
            }),
            "minecraft:single_option" => {
                let control = SingleOptionInput {
                    width: fields.bounded("width", 200, 1024)?,
                    entries: fields
                        .require("options")?
                        .list()?
                        .into_iter()
                        .map(|value| Entry::decode(value, registry))
                        .collect::<Result<_>>()?,
                    label,
                    label_visible: fields.default("label_visible", true, Source::boolean)?,
                };
                control.validate()?;
                Self::SingleOption(control)
            }
            "minecraft:text" => {
                let control = TextInput {
                    width: fields.bounded("width", 200, 1024)?,
                    label,
                    label_visible: fields.default("label_visible", true, Source::boolean)?,
                    initial: fields.default("initial", String::new(), Source::string)?,
                    max_length: fields.bounded("max_length", 32, i32::MAX)?,
                    multiline: fields.opt("multiline", |value| {
                        MultilineOptions::decode(value, registry)
                    })?,
                };
                control.validate()?;
                Self::Text(control)
            }
            _ => return Err(invalid(format!("unknown input control type {kind}"))),
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        let (kind, label, width, label_visible) = match self {
            Self::Boolean(control) => {
                fields.nondefault("initial", control.initial, false, |v| ops.boolean(v));
                fields.nondefault("on_true", control.on_true.as_str(), "true", |v| {
                    ops.string(v)
                });
                fields.nondefault("on_false", control.on_false.as_str(), "false", |v| {
                    ops.string(v)
                });
                ("minecraft:boolean", &control.label, 200, true)
            }
            Self::NumberRange(control) => {
                fields.nondefault(
                    "label_format",
                    control.label_format.as_str(),
                    NumberRangeInput::DEFAULT_LABEL_FORMAT,
                    |v| ops.string(v),
                );
                control.range_info.write_fields(&mut fields, ops)?;
                (
                    "minecraft:number_range",
                    &control.label,
                    control.width,
                    true,
                )
            }
            Self::SingleOption(control) => {
                control.validate()?;
                fields.put(
                    "options",
                    ops.list(
                        control
                            .entries
                            .iter()
                            .map(|entry| entry.encode(ops, registry))
                            .collect::<Result<_>>()?,
                    ),
                );
                (
                    "minecraft:single_option",
                    &control.label,
                    control.width,
                    control.label_visible,
                )
            }
            Self::Text(control) => {
                control.validate()?;
                fields.nondefault("initial", control.initial.as_str(), "", |v| ops.string(v));
                fields.nondefault("max_length", control.max_length, 32, |v| ops.int(v));
                if let Some(options) = &control.multiline {
                    fields.put("multiline", options.encode(ops, registry)?);
                }
                (
                    "minecraft:text",
                    &control.label,
                    control.width,
                    control.label_visible,
                )
            }
        };
        fields.put("type", ops.string(kind));
        fields.put("label", ops.component(label)?);
        fields.nondefault("width", bounded("width", width, 1024)?, 200, |v| ops.int(v));
        fields.nondefault("label_visible", label_visible, true, |v| ops.boolean(v));
        Ok(fields.finish())
    }
}

impl Codec for Entry {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        if let Ok(fields) = value.object() {
            Ok(Self {
                id: fields.require("id")?.string()?,
                display: fields.opt("display", Source::component)?,
                initial: fields.default("initial", false, Source::boolean)?,
            })
        } else {
            Ok(Self {
                id: value.string()?,
                display: None,
                initial: false,
            })
        }
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        fields.put("id", ops.string(&self.id));
        if let Some(display) = &self.display {
            fields.put("display", ops.component(display)?);
        }
        fields.nondefault("initial", self.initial, false, |v| ops.boolean(v));
        Ok(fields.finish())
    }
}

impl Codec for MultilineOptions {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        Ok(Self {
            max_lines: fields.opt("max_lines", |v| bounded("max_lines", v.int()?, i32::MAX))?,
            height: fields.opt("height", |v| bounded("height", v.int()?, Self::MAX_HEIGHT))?,
        })
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        for (key, value, max) in [
            ("max_lines", self.max_lines, i32::MAX),
            ("height", self.height, Self::MAX_HEIGHT),
        ] {
            if let Some(value) = value {
                fields.put(key, ops.int(bounded(key, value, max)?));
            }
        }
        Ok(fields.finish())
    }
}

data_codec!(InputControl, RangeInfo, Entry, MultilineOptions);
