use super::super::text::Component;
use super::{DialogError, MAX_WIDTH, MESSAGE_WIDTH, width};
use std::cmp::Ordering;

pub fn is_valid_variable_name(name: &str) -> bool {
    name.encode_utf16().all(|unit| {
        if unit <= 0x7f {
            (unit as u8).is_ascii_alphanumeric() || unit == u16::from(b'_')
        } else {
            super::variable_chars::LETTER_OR_DIGIT
                .binary_search_by(|&(start, end)| {
                    if unit < start {
                        Ordering::Greater
                    } else if unit > end {
                        Ordering::Less
                    } else {
                        Ordering::Equal
                    }
                })
                .is_ok()
        }
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogInput {
    key: String,
    pub label: Component,
    kind: InputKind,
}
#[derive(Debug, Clone, PartialEq)]
pub enum InputKind {
    Boolean(BooleanDialogInput),
    NumberRange(NumberRangeDialogInput),
    SingleOption(SingleOptionDialogInput),
    Text(TextDialogInput),
}

impl DialogInput {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<Component>,
        kind: InputKind,
    ) -> Result<Self, DialogError> {
        let key = key.into();
        if !is_valid_variable_name(&key) {
            return Err(DialogError::InvalidVariable);
        }
        Ok(Self {
            key,
            label: label.into(),
            kind,
        })
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn kind(&self) -> &InputKind {
        &self.kind
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BooleanDialogInput {
    pub initial: bool,
    pub on_true: String,
    pub on_false: String,
}
impl Default for BooleanDialogInput {
    fn default() -> Self {
        Self {
            initial: false,
            on_true: "true".into(),
            on_false: "false".into(),
        }
    }
}
impl BooleanDialogInput {
    pub fn substitute(&self, value: bool) -> &str {
        if value { &self.on_true } else { &self.on_false }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NumberRangeDialogInput {
    width: i32,
    pub label_format: String,
    start: f32,
    end: f32,
    initial: Option<f32>,
    step: Option<f32>,
}
impl NumberRangeDialogInput {
    pub fn new(start: f32, end: f32) -> Self {
        Self {
            width: MESSAGE_WIDTH,
            label_format: "options.generic_value".into(),
            start,
            end,
            initial: None,
            step: None,
        }
    }
    pub fn with_width(mut self, value: i32) -> Result<Self, DialogError> {
        self.width = width(value, MAX_WIDTH)?;
        Ok(self)
    }
    pub fn with_initial(mut self, value: Option<f32>) -> Result<Self, DialogError> {
        if let Some(value) = value {
            super::super::util::BoundChecker::require_float_range(
                value, "initial", self.start, self.end,
            )
            .map_err(|_| DialogError::InvalidInitial)?;
        }
        self.initial = value;
        Ok(self)
    }
    pub fn with_step(mut self, value: Option<f32>) -> Result<Self, DialogError> {
        if value.is_some_and(|value| !value.is_finite() || value <= 0.0) {
            return Err(DialogError::InvalidStep);
        }
        self.step = value;
        Ok(self)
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionEntry {
    pub id: String,
    pub display: Option<Component>,
    pub initial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingleOptionDialogInput {
    options: Vec<OptionEntry>,
    width: i32,
    pub label_visible: bool,
}
impl SingleOptionDialogInput {
    pub fn new(options: Vec<OptionEntry>) -> Result<Self, DialogError> {
        if options.is_empty() {
            return Err(DialogError::MissingOptions);
        }
        if options.iter().filter(|option| option.initial).count() > 1 {
            return Err(DialogError::MultipleInitialOptions);
        }
        Ok(Self {
            options,
            width: MESSAGE_WIDTH,
            label_visible: true,
        })
    }
    pub fn with_width(mut self, value: i32) -> Result<Self, DialogError> {
        self.width = width(value, MAX_WIDTH)?;
        Ok(self)
    }
    pub fn width(&self) -> i32 {
        self.width
    }
    pub fn options(&self) -> &[OptionEntry] {
        &self.options
    }
    pub fn initial_option(&self) -> &OptionEntry {
        self.options
            .iter()
            .find(|option| option.initial)
            .unwrap_or(&self.options[0])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultilineOptions {
    max_lines: Option<i32>,
    height: Option<i32>,
}
impl MultilineOptions {
    pub fn new(max_lines: Option<i32>, height: Option<i32>) -> Result<Self, DialogError> {
        if max_lines.is_some_and(|count| count <= 0) {
            return Err(DialogError::InvalidMaxLines);
        }
        if height.is_some_and(|height| !(1..=512).contains(&height)) {
            return Err(DialogError::InvalidHeight);
        }
        Ok(Self { max_lines, height })
    }
    pub fn max_lines(self) -> Option<i32> {
        self.max_lines
    }
    pub fn height(self) -> Option<i32> {
        self.height
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDialogInput {
    width: i32,
    pub label_visible: bool,
    initial: String,
    max_length: i32,
    pub multiline: Option<MultilineOptions>,
}
impl Default for TextDialogInput {
    fn default() -> Self {
        Self {
            width: MESSAGE_WIDTH,
            label_visible: true,
            initial: String::new(),
            max_length: 32,
            multiline: None,
        }
    }
}
impl TextDialogInput {
    pub fn new(initial: impl Into<String>, max_length: i32) -> Result<Self, DialogError> {
        let initial = initial.into();
        if max_length <= 0 {
            return Err(DialogError::InvalidLength);
        }
        if initial.encode_utf16().count() > max_length as usize {
            return Err(DialogError::InvalidInitial);
        }
        Ok(Self {
            initial,
            max_length,
            ..Self::default()
        })
    }
    pub fn with_width(mut self, value: i32) -> Result<Self, DialogError> {
        self.width = width(value, MAX_WIDTH)?;
        Ok(self)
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
