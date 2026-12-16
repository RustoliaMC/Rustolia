use super::Util;
use crate::canvas_vendor_api::brigadier::{StringRange, Suggestion, Suggestions};
use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingWorld;

impl fmt::Display for MissingWorld {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Cannot pass location with null world to server location construction")
    }
}

impl Error for MissingWorld {}

#[derive(Clone, Debug)]
pub struct ServerLocation<W> {
    pub level: W,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl<W> ServerLocation<W> {
    pub fn from_bukkit(
        world: Option<W>,
        position: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<Self, MissingWorld> {
        Ok(Self {
            level: world.ok_or(MissingWorld)?,
            position,
            yaw,
            pitch,
        })
    }

    pub fn from_location(
        world: Option<W>,
        position: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Option<Self> {
        Self::from_bukkit(world, position, yaw, pitch).ok()
    }

    pub fn level(&self) -> &W {
        &self.level
    }

    pub fn pos(&self) -> [f64; 3] {
        self.position
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    pub fn java_hash(&self, level_hash: impl FnOnce(&W) -> i32) -> i32 {
        let [x, y, z] = self.position.map(double_bits);
        let fold = |bits| (bits ^ (bits >> 32)) as i32;
        let position = fold(x)
            .wrapping_mul(31)
            .wrapping_add(fold(y))
            .wrapping_mul(31)
            .wrapping_add(fold(z));
        [
            position,
            float_bits(self.yaw) as i32,
            float_bits(self.pitch) as i32,
        ]
        .into_iter()
        .fold(level_hash(&self.level), |hash, part| {
            hash.wrapping_mul(31).wrapping_add(part)
        })
    }
}

impl<W: PartialEq> PartialEq for ServerLocation<W> {
    fn eq(&self, other: &Self) -> bool {
        self.level == other.level
            && self.position.map(double_bits) == other.position.map(double_bits)
            && float_bits(self.yaw) == float_bits(other.yaw)
            && float_bits(self.pitch) == float_bits(other.pitch)
    }
}

impl<W: Eq> Eq for ServerLocation<W> {}

impl<W: Hash> Hash for ServerLocation<W> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.level.hash(state);
        self.position.map(double_bits).hash(state);
        float_bits(self.yaw).hash(state);
        float_bits(self.pitch).hash(state);
    }
}

fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    }
}

fn float_bits(value: f32) -> u32 {
    if value.is_nan() {
        0x7fc0_0000
    } else {
        value.to_bits()
    }
}

impl<W: AsRef<str>> fmt::Display for ServerLocation<W> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, z] = self.position.map(java_double);
        write!(
            out,
            "ServerLocation=[world={},pos=({x}, {y}, {z}),yaw={},pitch={}]",
            Util::world_name(self.level.as_ref()),
            java_float(self.yaw),
            java_float(self.pitch)
        )
    }
}

fn java_double(value: f64) -> String {
    java_real(
        value,
        || format!("{value:e}"),
        |text| text.parse::<f64>() == Ok(value),
    )
}

fn java_float(value: f32) -> String {
    java_real(
        f64::from(value),
        || format!("{value:e}"),
        |text| text.parse::<f32>() == Ok(value),
    )
}

fn java_real(
    value: f64,
    shortest: impl FnOnce() -> String,
    round_trips: impl FnOnce(&str) -> bool,
) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    if value == 0.0 {
        return format!("{value:.1}");
    }

    let shortest = shortest();
    let (mantissa, _) = shortest.split_once('e').unwrap();
    let digits = mantissa.bytes().filter(u8::is_ascii_digit).count();
    // Java chooses the closest round-tripping decimal, with at least
    // two significant digits considered even when one would round-trip.
    let nearest = format!("{:.*e}", digits.max(2) - 1, value);
    let decimal = if round_trips(&nearest) {
        &nearest
    } else {
        &shortest
    };
    let (mantissa, exponent) = decimal.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    if !(-3..7).contains(&exponent) {
        return if mantissa.contains('.') {
            format!("{mantissa}E{exponent}")
        } else {
            format!("{mantissa}.0E{exponent}")
        };
    }

    let (sign, mantissa) = mantissa
        .strip_prefix('-')
        .map_or(("", mantissa), |m| ("-", m));
    let digits = mantissa.replace('.', "");
    if exponent < 0 {
        let zeros = (-exponent - 1) as usize;
        return format!("{sign}0.{:0>zeros$}{digits}", "");
    }
    let point = exponent as usize + 1;
    if point < digits.len() {
        let (whole, fraction) = digits.split_at(point);
        format!("{sign}{whole}.{fraction}")
    } else {
        format!("{sign}{digits:0<point$}.0")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilentLogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SilentLogger;

impl SilentLogger {
    pub const CALLER: &str = "io.canvasmc.canvas.util.SilentLogger";

    pub fn fully_qualified_caller_name(&self) -> &'static str {
        Self::CALLER
    }

    pub fn name(&self) -> Option<&str> {
        None
    }

    pub fn enabled(&self) -> bool {
        false
    }

    pub fn is_enabled(&self, _level: SilentLogLevel, _marker: Option<&str>) -> bool {
        false
    }

    pub fn is_trace_enabled(&self, marker: Option<&str>) -> bool {
        self.is_enabled(SilentLogLevel::Trace, marker)
    }

    pub fn is_debug_enabled(&self, marker: Option<&str>) -> bool {
        self.is_enabled(SilentLogLevel::Debug, marker)
    }

    pub fn is_info_enabled(&self, marker: Option<&str>) -> bool {
        self.is_enabled(SilentLogLevel::Info, marker)
    }

    pub fn is_warn_enabled(&self, marker: Option<&str>) -> bool {
        self.is_enabled(SilentLogLevel::Warn, marker)
    }

    pub fn is_error_enabled(&self, marker: Option<&str>) -> bool {
        self.is_enabled(SilentLogLevel::Error, marker)
    }

    pub fn handle_normalized_logging_call(
        &self,
        _level: SilentLogLevel,
        _marker: Option<&str>,
        _message_pattern: &str,
        _arguments: &[&dyn fmt::Debug],
        _cause: Option<&dyn Error>,
    ) {
    }

    pub fn log(&self, _message: fmt::Arguments<'_>) {}
}

#[derive(Clone, Debug, Default)]
pub struct StringSuggestionProvider(Vec<Suggestion>);

impl StringSuggestionProvider {
    pub fn new<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self(
            values
                .into_iter()
                .map(|value| Suggestion::new(StringRange::default(), value, None))
                .collect(),
        )
    }

    fn matching(&self, remaining: &str) -> Vec<&Suggestion> {
        let prefix = remaining.to_lowercase();
        let mut seen = HashSet::new();
        let mut matches: Vec<_> = self
            .0
            .iter()
            .filter(|candidate| {
                candidate.text != remaining
                    && matches_suggestion_prefix(&prefix, &candidate.text.to_lowercase())
                    && seen.insert(candidate.text.as_str())
            })
            .collect();
        matches.sort_by(|left, right| left.compare_ignore_case(right));
        matches
    }

    pub fn suggestions(&self, remaining: &str) -> Vec<&str> {
        self.matching(remaining)
            .into_iter()
            .map(|candidate| candidate.text.as_str())
            .collect()
    }

    /// `start` is the UTF-16 offset where the builder's remaining input begins.
    pub fn get_suggestions(&self, input: &str, start: usize) -> Option<Suggestions> {
        let end = input.encode_utf16().count();
        if start > end {
            return None;
        }
        let byte_start = input
            .char_indices()
            .scan(0, |offset, (index, ch)| {
                let current = *offset;
                *offset += ch.len_utf16();
                Some((current, index))
            })
            .chain([(end, input.len())])
            .find_map(|(offset, index)| (offset == start).then_some(index));
        let Some(byte_start) = byte_start else {
            // A remaining string that begins with a low surrogate cannot match a Rust candidate.
            return Some(Suggestions::default());
        };
        let range = StringRange::new(start, end);
        let values: Vec<_> = self
            .matching(&input[byte_start..])
            .into_iter()
            .map(|candidate| Suggestion::new(range, candidate.text.clone(), None))
            .collect();
        Some(if values.is_empty() {
            Suggestions::default()
        } else {
            Suggestions { range, values }
        })
    }
}

fn matches_suggestion_prefix(prefix: &str, input: &str) -> bool {
    input.starts_with(prefix)
        || input
            .match_indices(['.', '_', '/'])
            .any(|(index, _)| input[index + 1..].starts_with(prefix))
}
