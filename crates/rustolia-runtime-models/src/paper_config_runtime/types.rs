use super::{ConfigError, Node, Result};
use std::{fmt, str::FromStr};

/// A numeric setting that accepts either one configured sentinel or a number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OptionalNumber<T, const DISABLED: bool>(pub Option<T>);

pub type IntOr<const DISABLED: bool = false> = OptionalNumber<i32, DISABLED>;
pub type DoubleOr<const DISABLED: bool = false> = OptionalNumber<f64, DISABLED>;

pub trait Number: Copy {
    const NAME: &'static str;
    fn from_node(node: &Node) -> Option<Self>;
    fn numeric_value(self) -> f64;
    fn into_node(self) -> Node;
}

fn parsable_decimal(text: &str) -> bool {
    let text = text.strip_prefix('-').unwrap_or(text);
    let mut digits = 0;
    let mut dots = 0;
    for byte in text.bytes() {
        match byte {
            b'0'..=b'9' => digits += 1,
            b'.' => dots += 1,
            _ => return false,
        }
    }
    digits > 0 && dots <= 1 && !text.ends_with('.')
}

impl Number for i32 {
    const NAME: &'static str = "int";

    fn from_node(node: &Node) -> Option<Self> {
        match node {
            // Java Number.intValue narrows longs and saturates floating-point inputs.
            Node::Integer(value) => Some(*value as i32),
            Node::Float(value) => Some(*value as i32),
            Node::String(value) if parsable_decimal(value) => value.parse().ok(),
            _ => None,
        }
    }

    fn numeric_value(self) -> f64 {
        self.into()
    }
    fn into_node(self) -> Node {
        self.into()
    }
}

impl Number for f64 {
    const NAME: &'static str = "double";

    fn from_node(node: &Node) -> Option<Self> {
        match node {
            Node::Integer(_) | Node::Float(_) => node.as_f64(),
            Node::String(value) if parsable_decimal(value) => value.parse().ok(),
            _ => None,
        }
    }

    fn numeric_value(self) -> f64 {
        self
    }
    fn into_node(self) -> Node {
        Node::Float(self)
    }
}

impl<T: Number, const DISABLED: bool> OptionalNumber<T, DISABLED> {
    pub const SENTINEL: &'static str = if DISABLED { "disabled" } else { "default" };
    pub const EMPTY: Self = Self(None);

    pub fn parse(node: &Node, below_zero_to_empty: bool) -> Result<Self> {
        if node
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(Self::SENTINEL))
        {
            return Ok(Self::EMPTY);
        }
        let value = T::from_node(node).ok_or_else(|| {
            ConfigError::new(format!(
                "{} is not a(n) {} or '{}'",
                node.scalar_text().as_deref().unwrap_or("value"),
                T::NAME,
                Self::SENTINEL
            ))
        })?;
        if below_zero_to_empty && value.numeric_value() < 0.0 {
            Ok(Self::EMPTY)
        } else {
            Ok(Self(Some(value)))
        }
    }

    pub fn to_node(self) -> Node {
        self.0
            .map_or_else(|| Self::SENTINEL.into(), Number::into_node)
    }

    pub fn or(self, fallback: T) -> T {
        self.0.unwrap_or(fallback)
    }
    pub fn is_defined(self) -> bool {
        self.0.is_some()
    }
}

impl<T: Number> OptionalNumber<T, true> {
    pub fn enabled(self) -> bool {
        self.is_defined()
    }
    pub fn test(self, predicate: impl FnOnce(T) -> bool) -> bool {
        self.0.is_some_and(predicate)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BooleanOrDefault(pub Option<bool>);

impl BooleanOrDefault {
    pub fn parse(node: &Node) -> Result<Self> {
        match node {
            Node::Bool(value) => Ok(Self(Some(*value))),
            Node::String(value) => match value.to_ascii_lowercase().as_str() {
                "default" => Ok(Self(None)),
                "true" => Ok(Self(Some(true))),
                "false" => Ok(Self(Some(false))),
                _ => Err(ConfigError::new(format!(
                    "{value} is not a boolean or 'default'"
                ))),
            },
            _ => Err(ConfigError::new("Expected a boolean or 'default'")),
        }
    }

    pub fn or(self, fallback: bool) -> bool {
        self.0.unwrap_or(fallback)
    }
    pub fn to_node(self) -> Node {
        match self.0 {
            Some(true) => "true",
            Some(false) => "false",
            None => "default",
        }
        .into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duration {
    value: String,
    seconds: i32,
}

impl Duration {
    pub fn of(value: &str) -> Result<Self> {
        value.parse()
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn seconds(&self) -> i64 {
        self.seconds.into()
    }
    pub fn ticks(&self) -> i64 {
        self.seconds() * 20
    }

    pub fn from_node(node: &Node) -> Result<Self> {
        node.scalar_text()
            .ok_or_else(|| ConfigError::new("Expected a duration scalar"))?
            .parse()
    }
}

impl FromStr for Duration {
    type Err = ConfigError;

    fn from_str(value: &str) -> Result<Self> {
        let unit = value
            .bytes()
            .rev()
            .find(|byte| *byte != b' ')
            .ok_or_else(|| ConfigError::new("Expected a nonempty duration"))?;
        let multiplier = match unit {
            b'd' => 86_400.0,
            b'h' => 3_600.0,
            b'm' => 60.0,
            _ => 1.0,
        };
        let number: String = value
            .chars()
            .filter(|ch| ch.is_ascii_digit() || matches!(ch, '-' | '.'))
            .collect();
        // Paper strips everything except ASCII digits, '-' and '.', then narrows to a Java int.
        let seconds = (number.parse::<f64>().unwrap_or(0.0) * multiplier) as i32;
        Ok(Self {
            value: value.to_owned(),
            seconds,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DurationOrDisabled(pub Option<Duration>);

impl DurationOrDisabled {
    pub fn parse(node: &Node) -> Result<Self> {
        let value = node
            .as_str()
            .ok_or_else(|| ConfigError::new("Expected a duration or 'disabled'"))?;
        if value.eq_ignore_ascii_case("disabled") {
            Ok(Self(None))
        } else {
            Duration::of(value).map(|duration| Self(Some(duration)))
        }
    }

    pub fn or(self, fallback: Duration) -> Duration {
        self.0.unwrap_or(fallback)
    }
    pub fn to_node(&self) -> Node {
        self.0.as_ref().map_or("disabled", Duration::value).into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum EngineMode {
    #[default]
    Hide = 1,
    Obfuscate = 2,
    ObfuscateLayer = 3,
}

impl EngineMode {
    pub fn id(self) -> i32 {
        self as i32
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Hide => "hide ores",
            Self::Obfuscate => "obfuscate",
            Self::ObfuscateLayer => "obfuscate layer",
        }
    }
}

impl TryFrom<i32> for EngineMode {
    type Error = ConfigError;

    fn try_from(id: i32) -> Result<Self> {
        match id {
            1 => Ok(Self::Hide),
            2 => Ok(Self::Obfuscate),
            3 => Ok(Self::ObfuscateLayer),
            _ => Err(ConfigError::new(format!("No enum constant with id {id}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackKind {
    ArrowDespawnRate,
    AutosavePeriod,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FallbackContext {
    pub arrow_despawn_rate: Option<i32>,
    pub autosave_period: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FallbackValue {
    pub kind: FallbackKind,
    pub configured: Option<i32>,
}

impl FallbackValue {
    pub fn parse(kind: FallbackKind, node: &Node) -> Result<Self> {
        let configured = match node {
            Node::String(text) if text.eq_ignore_ascii_case("default") => None,
            Node::String(text) if parsable_decimal(text) => Some(
                text.parse::<i32>()
                    .map_err(|_| ConfigError::new(format!("{text} is not an integer")))?,
            ),
            Node::Integer(value) => Some(
                i32::try_from(*value)
                    .map_err(|_| ConfigError::new("Expected a 32-bit integer or 'default'"))?,
            ),
            _ => return Err(ConfigError::new("Expected an integer or 'default'")),
        };
        Ok(Self {
            kind,
            configured: configured.filter(|value| *value >= 0),
        })
    }

    pub fn value(self, context: FallbackContext) -> Result<i32> {
        let fallback = match self.kind {
            FallbackKind::ArrowDespawnRate => context.arrow_despawn_rate,
            FallbackKind::AutosavePeriod => context.autosave_period,
        }
        .ok_or_else(|| ConfigError::new(format!("Missing fallback context for {:?}", self.kind)))?;
        Ok(self.configured.unwrap_or(fallback))
    }

    pub fn to_node(self) -> Node {
        Node::String(
            self.configured
                .map_or_else(|| "default".to_owned(), |value| value.to_string()),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrowDespawnRate(FallbackValue);

impl ArrowDespawnRate {
    pub fn parse(node: &Node) -> Result<Self> {
        FallbackValue::parse(FallbackKind::ArrowDespawnRate, node).map(Self)
    }

    pub fn value(self, spigot_arrow_despawn_rate: i32) -> i32 {
        self.0.configured.unwrap_or(spigot_arrow_despawn_rate)
    }

    pub fn to_node(self) -> Node {
        self.0.to_node()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutosavePeriod(FallbackValue);

impl AutosavePeriod {
    pub fn parse(node: &Node) -> Result<Self> {
        FallbackValue::parse(FallbackKind::AutosavePeriod, node).map(Self)
    }

    pub fn value(self, server_autosave_period: i32) -> i32 {
        self.0.configured.unwrap_or(server_autosave_period)
    }

    pub fn to_node(self) -> Node {
        self.0.to_node()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DespawnRange {
    pub horizontal: IntOr,
    pub vertical: IntOr,
    pub long_syntax: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DespawnShape {
    Cylinder,
    Ellipsoid,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedDespawnRange {
    horizontal_squared: f64,
    ratio: f64,
    vertical: f64,
}

impl DespawnRange {
    pub fn parse(node: &Node) -> Result<Self> {
        match (node.get(&["horizontal"]), node.get(&["vertical"])) {
            (Some(horizontal), Some(vertical)) => Ok(Self {
                horizontal: IntOr::parse(horizontal, false).map_err(|e| e.at(&["horizontal"]))?,
                vertical: IntOr::parse(vertical, false).map_err(|e| e.at(&["vertical"]))?,
                long_syntax: true,
            }),
            (None, None) => {
                let limit = IntOr::parse(node, false)?;
                Ok(Self {
                    horizontal: limit,
                    vertical: limit,
                    long_syntax: false,
                })
            }
            _ => Err(ConfigError::new(
                "Expected both horizontal and vertical despawn ranges to be defined",
            )),
        }
    }

    pub fn to_node(self) -> Node {
        if self.long_syntax {
            Node::Map(
                [
                    ("horizontal".to_owned(), self.horizontal.to_node()),
                    ("vertical".to_owned(), self.vertical.to_node()),
                ]
                .into(),
            )
        } else {
            self.vertical.to_node()
        }
    }

    pub fn resolve(self, default: i32, identifier: &str) -> Result<ResolvedDespawnRange> {
        let vertical = f64::from(self.vertical.or(default));
        let horizontal = f64::from(self.horizontal.or(default));
        for (direction, limit) in [("Vertical", vertical), ("Horizontal", horizontal)] {
            if limit <= 0.0 {
                return Err(ConfigError::new(format!(
                    "{direction} limit must be greater than 0 for {identifier}"
                )));
            }
        }
        let horizontal_squared = horizontal * horizontal;
        Ok(ResolvedDespawnRange {
            horizontal_squared,
            ratio: horizontal_squared / (vertical * vertical),
            vertical,
        })
    }
}

impl ResolvedDespawnRange {
    pub fn should_despawn(
        self,
        shape: DespawnShape,
        dx_squared: f64,
        dy_squared: f64,
        dz_squared: f64,
        dy: f64,
    ) -> bool {
        match shape {
            DespawnShape::Ellipsoid => {
                dx_squared + dz_squared + dy_squared * self.ratio > self.horizontal_squared
            }
            DespawnShape::Cylinder => {
                dx_squared + dz_squared > self.horizontal_squared || dy > self.vertical
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DateTimeFormatterOrDefault(Option<String>);

impl DateTimeFormatterOrDefault {
    pub fn parse(node: &Node) -> Result<Self> {
        let Some(pattern) = node.scalar_text().filter(|value| value != "default") else {
            return Ok(Self::default());
        };
        if !valid_datetime_pattern(&pattern) {
            return Err(ConfigError::new(format!(
                "Failed to parse pattern '{pattern}' to a valid DateTimeFormatter format"
            )));
        }
        Ok(Self(Some(pattern)))
    }

    pub fn pattern(&self) -> Option<&str> {
        self.0.as_deref()
    }
    pub fn to_node(&self) -> Node {
        self.pattern().unwrap_or("default").into()
    }
}

fn valid_datetime_pattern(pattern: &str) -> bool {
    let mut chars = pattern.chars().peekable();
    let mut in_quote = false;
    let mut optional = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.next_if_eq(&'\'').is_none() {
                in_quote = !in_quote;
            }
            continue;
        }
        if in_quote {
            continue;
        }
        match ch {
            '[' => optional += 1,
            ']' if optional > 0 => optional -= 1,
            ']' | '{' | '}' | '#' => return false,
            letter if letter.is_ascii_alphabetic() => {
                let mut ch = letter;
                let mut count = 1;
                while chars.next_if_eq(&ch).is_some() {
                    count += 1;
                }
                if ch == 'p' {
                    let Some(next) = chars.next_if(char::is_ascii_alphabetic) else {
                        return false;
                    };
                    ch = next;
                    count = 1;
                    while chars.next_if_eq(&ch).is_some() {
                        count += 1;
                    }
                }
                let valid = match ch {
                    'G' | 'Q' | 'q' | 'M' | 'L' | 'E' | 'e' | 'Z' | 'X' | 'x' => count <= 5,
                    'c' => count <= 5 && count != 2,
                    'a' | 'F' | 'W' => count == 1,
                    'd' | 'H' | 'h' | 'K' | 'k' | 'm' | 's' | 'w' => count <= 2,
                    'D' => count <= 3,
                    'z' => count <= 4,
                    'O' | 'v' => matches!(count, 1 | 4),
                    'B' => matches!(count, 1 | 4 | 5),
                    'V' => count == 2,
                    'S' => count <= 9,
                    'u' | 'y' | 'Y' | 'g' | 'A' | 'n' | 'N' => count <= 19,
                    _ => false,
                };
                if !valid {
                    return false;
                }
            }
            _ => {}
        }
    }
    !in_quote
}

impl fmt::Display for Duration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.value())
    }
}
