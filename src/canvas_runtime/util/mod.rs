//! Canvas runtime collections, guards, codecs, and formatting helpers.

pub mod codecs;
mod cpu_info;
pub mod map;
pub mod migration;
#[cfg(test)]
mod migration_random_tests;
mod misc;
pub mod random;
mod references;
mod tick_guard;
#[cfg(test)]
mod util_codecs_tests;
pub mod version;

pub use cpu_info::CpuInfoReport;
pub use misc::{
    MissingWorld, ServerLocation, SilentLogLevel, SilentLogger, StringSuggestionProvider,
};
pub use random::{FasterRandomSource, FasterRandomSourcePositionalRandomFactory};
pub use references::{
    CanonicalReference, CanonicalReferenceError, LockedReference, WeakConcurrentCollection,
    WeakIter,
};
pub use tick_guard::{
    GuardSeverity, TickCheckContext, TickDiagnostic, TickGuard, TickGuardError, TickLogCause,
    TickLogLevel, TickThread,
};

use crate::nbt_tags_server::resources::Identifier;
use crate::random::position_seed;
use crate::util_core::time::{self, TimeUnit};
use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvError, RecvTimeoutError};
use std::time::Duration;

fn copy_to_array<T>(values: impl IntoIterator<Item = T>, target: &mut Vec<Option<T>>) {
    let mut values = values.into_iter();
    for slot in target.iter_mut() {
        *slot = values.next();
        if slot.is_none() {
            return;
        }
    }
    target.extend(values.map(Some));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectingListError {
    IndexOutOfBounds { index: i32, len: usize },
    NoSuchElement,
    NoCurrentElement,
}

impl fmt::Display for CollectingListError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::IndexOutOfBounds { index, .. } if index < 0 => {
                write!(out, "Index ({index}) is negative")
            }
            Self::IndexOutOfBounds { index, len } => {
                write!(
                    out,
                    "Index ({index}) is greater than or equal to list size ({len})"
                )
            }
            Self::NoSuchElement => out.write_str("No such element"),
            Self::NoCurrentElement => out.write_str("No element to remove"),
        }
    }
}

impl std::error::Error for CollectingListError {}

#[derive(Clone, Debug)]
pub struct CollectingList<T>(Vec<T>);

impl<T> Default for CollectingList<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> CollectingList<T> {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
    pub fn copy_of(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.0.clone()
    }
    pub fn cast_all_to<U, E>(
        &self,
        convert: impl FnMut(&T) -> Result<U, E>,
    ) -> Result<CollectingList<U>, E> {
        self.iter()
            .map(convert)
            .collect::<Result<Vec<_>, _>>()
            .map(CollectingList)
    }

    pub fn add_all_not_present(&mut self, values: impl IntoIterator<Item = T>) -> &mut Self
    where
        T: PartialEq,
    {
        for value in values {
            if !self.0.contains(&value) {
                self.0.push(value);
            }
        }
        self
    }

    pub fn add_all(&mut self, values: impl IntoIterator<Item = T>) -> &mut Self {
        self.0.extend(values);
        self
    }

    pub fn add(&mut self, value: T) -> &mut Self {
        self.0.push(value);
        self
    }

    pub fn remove(&mut self, value: &T) -> &mut Self
    where
        T: PartialEq,
    {
        if let Some(index) = self.0.iter().position(|item| item == value) {
            self.0.remove(index);
        }
        self
    }

    pub fn sort(&mut self, compare: impl FnMut(&T, &T) -> Ordering) -> &mut Self {
        self.0.sort_by(compare);
        self
    }

    pub fn sort_natural(&mut self) -> &mut Self
    where
        T: Ord,
    {
        self.0.sort();
        self
    }

    pub fn clear(&mut self) -> &mut Self {
        self.0.clear();
        self
    }

    pub fn cursor(&mut self) -> CollectingListCursor<'_, T> {
        CollectingListCursor {
            list: self,
            next: 0,
            last: None,
        }
    }

    pub fn get_at(&self, index: i32) -> Result<&T, CollectingListError> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.get(index))
            .ok_or(CollectingListError::IndexOutOfBounds {
                index,
                len: self.len(),
            })
    }

    pub fn get_first(&self) -> Result<&T, CollectingListError> {
        self.first().ok_or(CollectingListError::NoSuchElement)
    }

    pub fn get_last(&self) -> Result<&T, CollectingListError> {
        self.last().ok_or(CollectingListError::NoSuchElement)
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.0.get(index)
    }
    pub fn first(&self) -> Option<&T> {
        self.0.first()
    }
    pub fn last(&self) -> Option<&T> {
        self.0.last()
    }
}

pub struct CollectingListCursor<'a, T> {
    list: &'a mut CollectingList<T>,
    next: usize,
    last: Option<usize>,
}

impl<T> CollectingListCursor<'_, T> {
    pub fn has_next(&self) -> bool {
        self.next < self.list.len()
    }

    pub fn next_item(&mut self) -> Result<&T, CollectingListError> {
        let value = self
            .list
            .get(self.next)
            .ok_or(CollectingListError::NoSuchElement)?;
        self.last = Some(self.next);
        self.next += 1;
        Ok(value)
    }

    pub fn remove_last(&mut self) -> Result<T, CollectingListError> {
        let index = self
            .last
            .take()
            .ok_or(CollectingListError::NoCurrentElement)?;
        self.next = index;
        Ok(self.list.0.remove(index))
    }
}

impl<'a, T> IntoIterator for &'a CollectingList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> IntoIterator for CollectingList<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

pub type Rgb = [u8; 3];

/// A styled parent with one colored child per Java UTF-16 code unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GradientComponent<S> {
    pub style: S,
    pub children: Vec<(u16, Rgb)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionalRandomFactory {
    Xoroshiro { seed_lo: i64, seed_hi: i64 },
    Legacy { seed: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionalRandom {
    Xoroshiro { seed_lo: i64, seed_hi: i64 },
    Legacy { state: u64 },
}

pub struct Util;

impl Util {
    pub const BUILD_PROJECT: &str = "canvas";
    /// The Canvas build API adapter delegates transport and lookup to the host.
    pub const CANVAS_CLIENT: version::CanvasVersionFetcher = version::CanvasVersionFetcher;

    pub fn get_random(factory: PositionalRandomFactory) -> PositionalRandom {
        match factory {
            PositionalRandomFactory::Xoroshiro { .. } => PositionalRandom::Xoroshiro {
                seed_lo: 0x9e37_79b9_7f4a_7c15_u64 as i64,
                seed_hi: 0x6a09_e667_f3bc_c909,
            },
            PositionalRandomFactory::Legacy { .. } => PositionalRandom::Legacy {
                state: 0x0005_deec_e66d,
            },
        }
    }

    pub fn derive(
        factory: PositionalRandomFactory,
        random: &mut PositionalRandom,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<(), &'static str> {
        let seed = position_seed(x, y, z);
        match (factory, random) {
            (
                PositionalRandomFactory::Xoroshiro { seed_lo, seed_hi },
                PositionalRandom::Xoroshiro {
                    seed_lo: lo,
                    seed_hi: hi,
                },
            ) => {
                *lo = seed ^ seed_lo;
                *hi = seed_hi;
            }
            (
                PositionalRandomFactory::Legacy { seed: factory_seed },
                PositionalRandom::Legacy { state },
            ) => {
                *state = ((seed ^ factory_seed) as u64 ^ 0x0005_deec_e66d) & ((1 << 48) - 1);
            }
            _ => return Err("unsupported random source for positional factory"),
        }
        Ok(())
    }

    pub fn join_future<T>(receiver: &Receiver<T>) -> Result<T, RecvError> {
        receiver.recv()
    }

    pub fn wait_for<T>(receiver: &Receiver<T>, wait: Duration) -> Result<T, RecvTimeoutError> {
        receiver.recv_timeout(wait)
    }

    /// Polls completion without consuming the outcome, including failed futures.
    pub fn wait_for_completion(is_done: impl Fn() -> bool, unit: TimeUnit, wait: i64) -> bool {
        Self::wait_for_completion_with(is_done, unit, wait, time::nanos, std::thread::park_timeout)
    }

    fn wait_for_completion_with(
        mut is_done: impl FnMut() -> bool,
        unit: TimeUnit,
        wait: i64,
        mut now: impl FnMut() -> i64,
        mut park: impl FnMut(Duration),
    ) -> bool {
        let nanos_per_unit = match unit {
            TimeUnit::Nanoseconds => 1,
            TimeUnit::Microseconds => 1_000,
            TimeUnit::Milliseconds => 1_000_000,
            TimeUnit::Seconds => 1_000_000_000,
            TimeUnit::Minutes => 60_000_000_000,
            TimeUnit::Hours => 3_600_000_000_000,
            TimeUnit::Days => 86_400_000_000_000,
        };
        let nanos = wait.saturating_mul(nanos_per_unit);
        let deadline = now().wrapping_add(nanos);
        while !is_done() {
            let remaining = deadline.wrapping_sub(now());
            if remaining <= 0 {
                break;
            }
            park(Duration::from_nanos(remaining.min(1_000_000) as u64));
        }
        is_done()
    }

    pub fn join_completion<T>(is_done: impl Fn() -> bool, join: impl FnOnce() -> T) -> T {
        while !is_done() {
            std::thread::park_timeout(Duration::from_nanos(100_000));
        }
        join()
    }

    pub fn remove_directory_contents_if(
        directory: &Path,
        mut predicate: impl FnMut(&Path) -> bool,
    ) -> io::Result<()> {
        if !directory.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "File provided was not a directory",
            ));
        }
        let mut clear = || -> io::Result<()> {
            // Files.walk without FOLLOW_LINKS visits a symlink root but never descends it.
            if fs::symlink_metadata(directory)?.is_symlink() {
                return Ok(());
            }
            let entries = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;
            for entry in entries {
                let path = entry.path();
                if path.is_file() && predicate(&path) {
                    fs::remove_file(path)?;
                }
            }
            Ok(())
        };
        clear().map_err(|error| io::Error::new(error.kind(), DirectoryCleanupError(error)))
    }

    pub fn gradient(text: &str, colors: &[Rgb]) -> Result<Vec<(char, Rgb)>, &'static str> {
        let code_units = gradient_children(text, colors)?;
        let mut index = 0;
        Ok(text
            .chars()
            .map(|ch| {
                index += ch.len_utf16();
                (ch, code_units[index - 1].1)
            })
            .collect())
    }

    /// The host supplies the style type and applies its builder to the parent.
    pub fn gradient_component<S>(
        text: &str,
        style: S,
        apply_style: impl FnOnce(&mut S),
        colors: &[Rgb],
    ) -> Result<GradientComponent<S>, &'static str> {
        Self::gradient_component_with_phase(text, style, Some(apply_style), colors, 0.0)
    }

    pub fn gradient_component_with_phase<S>(
        text: &str,
        mut style: S,
        apply_style: Option<impl FnOnce(&mut S)>,
        colors: &[Rgb],
        phase: f32,
    ) -> Result<GradientComponent<S>, &'static str> {
        validate_gradient(colors)?;
        if phase.abs() > 1.0 {
            return Err("Phase must be in range [-1, 1]");
        }
        if let Some(apply) = apply_style {
            apply(&mut style);
        }
        Ok(GradientComponent {
            style,
            children: gradient_children_with_phase(text, colors, phase)?,
        })
    }

    pub fn world_name(dimension: &str) -> String {
        let (namespace, path) = dimension
            .split_once(':')
            .unwrap_or(("minecraft", dimension));
        let path = path.replace(['/', ':'], "_");
        if namespace.is_empty() || namespace.eq_ignore_ascii_case("minecraft") {
            path
        } else {
            format!("{namespace}_{path}")
        }
    }

    pub fn get_level_name(dimension: &Identifier) -> String {
        Self::world_name(dimension.as_str())
    }

    /// Accepts the key supplied by a Bukkit world adapter.
    pub fn get_world_name(key: &str) -> Option<String> {
        Identifier::parse(key).map(|dimension| Self::get_level_name(&dimension))
    }

    pub fn capitalize(text: &str) -> String {
        let Some(first) = text.chars().next() else {
            return String::new();
        };
        let uppercase = java_uppercase_char(first);
        let mut result = String::with_capacity(text.len());
        result.push(uppercase);
        result.push_str(&text[first.len_utf8()..]);
        result
    }

    pub fn snake_to_camel_case(text: &str) -> String {
        Self::snake_to_camel_case_with(text, str::to_lowercase)
    }

    /// Lets a host supply Java's default-locale lowercase mapping.
    pub fn snake_to_camel_case_with(text: &str, lowercase: impl FnOnce(&str) -> String) -> String {
        if text.is_empty() {
            return String::new();
        }
        let text = text.trim_end_matches('_');
        assert!(!text.is_empty(), "Index 0 out of bounds for length 0");
        let mut parts = text.split('_');
        let mut result = lowercase(parts.next().unwrap_or_default());
        for part in parts {
            result.push_str(&Self::capitalize(part));
        }
        result
    }

    pub fn format_target_time(base_ns: i64, target_ns: i64) -> String {
        let difference = target_ns.wrapping_sub(base_ns);
        let amount = Self::format_nanos_to_largest_whole_unit(difference.wrapping_abs());
        if difference < 0 {
            format!("{amount} ago")
        } else {
            format!("in {amount}")
        }
    }

    pub fn format_nanos_to_largest_whole_unit(nanos: i64) -> String {
        if nanos < 1_000 {
            return format!("{nanos}ns");
        }
        if nanos < 1_000_000_000 {
            return format!("{}ms", nanos / 1_000_000);
        }
        let seconds = nanos / 1_000_000_000;
        if seconds < 60 {
            return format!("{seconds}s");
        }
        let (unit, scale) = time_unit(seconds as f64);
        let whole = seconds / scale;
        format!("{whole} {unit}{}", if whole == 1 { "" } else { "s" })
    }

    pub fn format_nanos_to_largest_decimal_unit(nanos: i64) -> String {
        if nanos < 1_000 {
            return format!("{}ns", format_two_decimals(nanos as f64));
        }
        if nanos < 1_000_000_000 {
            return format!("{}ms", format_two_decimals(nanos as f64 / 1_000_000.0));
        }
        let seconds = nanos as f64 / 1_000_000_000.0;
        if seconds < 60.0 {
            return format!("{}s", format_two_decimals(seconds));
        }
        let (unit, scale) = time_unit(seconds);
        let value = seconds / scale as f64;
        format!(
            "{} {unit}{}",
            format_two_decimals(value),
            if value == 1.0 { "" } else { "s" }
        )
    }

    pub fn ensure_schedule_handle<H: PartialEq>(
        expected: H,
        current: Option<H>,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        if current.as_ref() == Some(&expected) {
            Ok(())
        } else {
            Err(TickGuardError(reason.into()))
        }
    }

    /// Compares the host scheduler's task handle by identity.
    pub fn ensure_schedule_handle_identity<H>(
        expected: Option<&H>,
        current: Option<&H>,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        match (expected, current) {
            (None, None) => Ok(()),
            (Some(expected), Some(current)) if std::ptr::eq(expected, current) => Ok(()),
            _ => Err(TickGuardError(reason.into())),
        }
    }

    pub fn is_flag_enabled(value: Option<&str>) -> bool {
        value.is_some_and(|value| value.is_empty() || value.eq_ignore_ascii_case("true"))
    }

    pub fn is_flag_enabled_with(flag: &str, lookup: impl FnOnce(&str) -> Option<String>) -> bool {
        Self::is_flag_enabled(lookup(flag).as_deref())
    }
}

fn time_unit(seconds: f64) -> (&'static str, i64) {
    if seconds < 3_600.0 {
        ("minute", 60)
    } else if seconds < 86_400.0 {
        ("hour", 3_600)
    } else {
        ("day", 86_400)
    }
}

#[derive(Debug)]
struct DirectoryCleanupError(io::Error);

impl fmt::Display for DirectoryCleanupError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Couldn't clear directory contents")
    }
}

impl std::error::Error for DirectoryCleanupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn validate_gradient(colors: &[Rgb]) -> Result<(), &'static str> {
    if colors.len() < 2 {
        return Err("Gradients must have at least two colors!");
    }
    Ok(())
}

fn gradient_children(text: &str, colors: &[Rgb]) -> Result<Vec<(u16, Rgb)>, &'static str> {
    validate_gradient(colors)?;
    gradient_children_with_phase(text, colors, 0.0)
}

fn gradient_children_with_phase(
    text: &str,
    colors: &[Rgb],
    phase: f32,
) -> Result<Vec<(u16, Rgb)>, &'static str> {
    let sector_length = text.encode_utf16().count() / (colors.len() - 1);
    let negative = phase < 0.0;
    let phase = (if negative { 1.0 + phase } else { phase }) * sector_length as f32;
    let step = 1.0 / sector_length as f32;
    let mut color = 0;
    let mut index = 0;
    text.encode_utf16()
        .map(|unit| {
            if step * index as f32 > 1.0 {
                color += 1;
                index = 0;
            }
            let mut factor = step * (index as f32 + phase);
            index += 1;
            if factor > 1.0 {
                factor = 1.0 - (factor - 1.0);
            }
            if color + 1 >= colors.len() {
                return Err("Gradient color index out of bounds");
            }
            let at = |index: usize| {
                colors[if negative {
                    colors.len() - 1 - index
                } else {
                    index
                }]
            };
            let (first, next) = if negative && !colors.len().is_multiple_of(2) {
                (at(color + 1), at(color))
            } else {
                (at(color), at(color + 1))
            };
            let rgb = std::array::from_fn(|channel| {
                let first = f32::from(first[channel]);
                let interpolated = first + factor * (f32::from(next[channel]) - first);
                (f64::from(interpolated) + 0.5).floor() as u8
            });
            Ok((unit, rgb))
        })
        .collect()
}

fn java_uppercase_char(ch: char) -> char {
    match ch {
        // Character.toUpperCase(char) only sees the first UTF-16 unit.
        ch if ch.len_utf16() == 2 => ch,
        // These Greek letters have a simple uppercase alongside the full expansion.
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
            char::from_u32(ch as u32 + 8).unwrap()
        }
        '\u{1fb3}' => '\u{1fbc}',
        '\u{1fc3}' => '\u{1fcc}',
        '\u{1ff3}' => '\u{1ffc}',
        _ => {
            let mut uppercase = ch.to_uppercase();
            let first = uppercase.next().unwrap();
            if uppercase.next().is_none() {
                first
            } else {
                ch
            }
        }
    }
}

fn format_two_decimals(value: f64) -> String {
    // Java Formatter rounds the shortest decimal representation, with half-up ties.
    let decimal = value.abs().to_string();
    let (integral, fraction) = decimal.split_once('.').unwrap_or((&decimal, ""));
    let mut digits = fraction.bytes().chain(std::iter::repeat(b'0'));
    let mut hundredths =
        u32::from(digits.next().unwrap() - b'0') * 10 + u32::from(digits.next().unwrap() - b'0');
    hundredths += u32::from(digits.next().unwrap() >= b'5');
    let whole = integral
        .parse::<u64>()
        .expect("duration magnitude fits in u64");
    let sign = if value.is_sign_negative() { "-" } else { "" };
    format!(
        "{sign}{}.{:02}",
        whole + u64::from(hundredths / 100),
        hundredths % 100
    )
}

fn java_decimal_digit(unit: u16) -> Option<u16> {
    // Character.digit(char, radix) recognizes the BMP decimal digit blocks.
    const ZEROES: &[u16] = &[
        0x0030, 0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66,
        0x0ce6, 0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946,
        0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0,
        0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    let prefix = ZEROES.partition_point(|&zero| zero <= unit);
    let zero = ZEROES[prefix.checked_sub(1)?];
    let digit = unit - zero;
    (digit < 10).then_some(digit)
}

pub(crate) fn parse_java_int(text: &str) -> Option<i32> {
    let (negative, digits) = if let Some(digits) = text.strip_prefix('-') {
        (true, digits)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    if digits.is_empty() {
        return None;
    }
    let negative_value = digits.encode_utf16().try_fold(0_i32, |value, unit| {
        value
            .checked_mul(10)?
            .checked_sub(i32::from(java_decimal_digit(unit)?))
    })?;
    if negative {
        Some(negative_value)
    } else {
        negative_value.checked_neg()
    }
}
