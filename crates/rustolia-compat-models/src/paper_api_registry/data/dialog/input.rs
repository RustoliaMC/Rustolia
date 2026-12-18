//! Dialog inputs and their version-specific defaults.

use super::super::super::Result;
use super::super::positive;
use super::{Component, DEFAULT_MESSAGE_WIDTH, fields, range, validate};
use std::cmp::Ordering;

#[path = "variable_chars.rs"]
mod variable_chars;

fn validate_key(key: &str) -> Result<()> {
    validate(
        key.chars().all(|c| {
            if c.is_ascii() {
                return c.is_ascii_alphanumeric() || c == '_';
            }
            let Ok(code) = u16::try_from(u32::from(c)) else {
                return false;
            };
            variable_chars::LETTER_OR_DIGIT
                .binary_search_by(|&(first, last)| {
                    if last < code {
                        Ordering::Less
                    } else if first > code {
                        Ordering::Greater
                    } else {
                        Ordering::Equal
                    }
                })
                .is_ok()
        }),
        "key",
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum DialogInput {
    Boolean(BooleanDialogInput),
    NumberRange(NumberRangeDialogInput),
    SingleOption(SingleOptionDialogInput),
    Text(TextDialogInput),
}

impl DialogInput {
    pub fn key(&self) -> &str {
        match self {
            Self::Boolean(input) => input.key(),
            Self::NumberRange(input) => input.key(),
            Self::SingleOption(input) => input.key(),
            Self::Text(input) => input.key(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BooleanDialogInput {
    key: String,
    pub label: Component,
    pub initial: bool,
    pub on_true: String,
    pub on_false: String,
}

impl BooleanDialogInput {
    pub fn builder(key: impl Into<String>, label: Component) -> Result<BooleanInputBuilder> {
        let key = key.into();
        validate_key(&key)?;
        Ok(BooleanInputBuilder(Self {
            key,
            label,
            initial: false,
            on_true: "true".into(),
            on_false: "false".into(),
        }))
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

pub struct BooleanInputBuilder(BooleanDialogInput);

impl BooleanInputBuilder {
    fields!(initial: bool, on_true: String, on_false: String);

    pub fn build(self) -> BooleanDialogInput {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NumberRangeDialogInput {
    key: String,
    width: i32,
    pub label: Component,
    pub label_format: String,
    start: f32,
    end: f32,
    initial: Option<f32>,
    step: Option<f32>,
}

impl NumberRangeDialogInput {
    pub fn builder(
        key: impl Into<String>,
        label: Component,
        start: f32,
        end: f32,
    ) -> Result<NumberRangeInputBuilder> {
        let key = key.into();
        validate_key(&key)?;
        Ok(NumberRangeInputBuilder(Self {
            key,
            width: DEFAULT_MESSAGE_WIDTH,
            label,
            label_format: "options.generic_value".into(),
            start,
            end,
            initial: None,
            step: None,
        }))
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn start(&self) -> f32 {
        self.start
    }

    pub fn end(&self) -> f32 {
        self.end
    }

    pub fn initial(&self) -> Option<f32> {
        self.initial
    }

    pub fn step(&self) -> Option<f32> {
        self.step
    }
}

pub struct NumberRangeInputBuilder(NumberRangeDialogInput);

fn java_float_order(lhs: f32, rhs: f32) -> Ordering {
    match (lhs.is_nan(), rhs.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => lhs.total_cmp(&rhs),
    }
}

macro_rules! width_setter {
    () => {
        pub fn width(mut self, width: i32) -> Result<Self> {
            range(width, 1, 1024, "width")?;
            self.0.width = width;
            Ok(self)
        }
    };
}

impl NumberRangeInputBuilder {
    fields!(label_format: String);
    width_setter!();

    pub fn initial(mut self, initial: Option<f32>) -> Result<Self> {
        if let Some(value) = initial {
            validate(
                !java_float_order(value, self.0.start).is_lt()
                    && !java_float_order(value, self.0.end).is_gt(),
                "initial",
            )?;
        }
        self.0.initial = initial;
        Ok(self)
    }

    pub fn step(mut self, step: Option<f32>) -> Result<Self> {
        if let Some(step) = step {
            positive(step, "step")?;
        }
        self.0.step = step;
        Ok(self)
    }

    pub fn build(self) -> NumberRangeDialogInput {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionEntry {
    pub id: String,
    pub display: Option<Component>,
    pub initial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SingleOptionDialogInput {
    key: String,
    width: i32,
    options: Vec<OptionEntry>,
    pub label: Component,
    pub label_visible: bool,
}

impl SingleOptionDialogInput {
    pub fn builder(
        key: impl Into<String>,
        label: Component,
        options: Vec<OptionEntry>,
    ) -> Result<SingleOptionInputBuilder> {
        let key = key.into();
        validate_key(&key)?;
        validate(!options.is_empty(), "options")?;
        validate(
            options
                .iter()
                .filter(|entry| entry.initial)
                .nth(1)
                .is_none(),
            "initial",
        )?;
        Ok(SingleOptionInputBuilder(Self {
            key,
            width: DEFAULT_MESSAGE_WIDTH,
            options,
            label,
            label_visible: true,
        }))
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn entries(&self) -> &[OptionEntry] {
        &self.options
    }
}

pub struct SingleOptionInputBuilder(SingleOptionDialogInput);

impl SingleOptionInputBuilder {
    fields!(label_visible: bool);
    width_setter!();

    pub fn build(self) -> SingleOptionDialogInput {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultilineOptions {
    max_lines: Option<i32>,
    height: Option<i32>,
}

impl MultilineOptions {
    pub fn new(max_lines: Option<i32>, height: Option<i32>) -> Result<Self> {
        validate(max_lines.is_none_or(|lines| lines > 0), "max_lines")?;
        if let Some(height) = height {
            range(height, 1, 512, "height")?;
        }
        Ok(Self { max_lines, height })
    }

    pub fn max_lines(&self) -> Option<i32> {
        self.max_lines
    }

    pub fn height(&self) -> Option<i32> {
        self.height
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextDialogInput {
    key: String,
    width: i32,
    pub label: Component,
    pub label_visible: bool,
    initial: String,
    max_length: i32,
    pub multiline: Option<MultilineOptions>,
}

impl TextDialogInput {
    pub fn builder(key: impl Into<String>, label: Component) -> Result<TextInputBuilder> {
        let key = key.into();
        validate_key(&key)?;
        Ok(TextInputBuilder(Self {
            key,
            width: DEFAULT_MESSAGE_WIDTH,
            label,
            label_visible: true,
            initial: String::new(),
            max_length: 32,
            multiline: None,
        }))
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn initial(&self) -> &str {
        &self.initial
    }

    pub fn max_length(&self) -> i32 {
        self.max_length
    }
}

pub struct TextInputBuilder(TextDialogInput);

impl TextInputBuilder {
    fields!(initial: String, label_visible: bool, multiline: Option<MultilineOptions>);
    width_setter!();

    pub fn max_length(mut self, max_length: i32) -> Result<Self> {
        validate(max_length > 0, "max_length")?;
        self.0.max_length = max_length;
        Ok(self)
    }

    pub fn build(self) -> Result<TextDialogInput> {
        validate(
            self.0.initial.encode_utf16().count() <= self.0.max_length as usize,
            "initial",
        )?;
        Ok(self.0)
    }
}
