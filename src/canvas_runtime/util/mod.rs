//! Canvas runtime collections, guards, codecs, and formatting helpers.

pub mod codecs;
pub mod map;
pub mod migration;
#[cfg(test)]
mod migration_random_tests;
mod misc;
pub mod random;
mod references;
mod tick_guard;
pub mod version;

pub use misc::{MissingWorld, ServerLocation, SilentLogLevel, SilentLogger};
pub use random::{FasterRandomSource, FasterRandomSourcePositionalRandomFactory};
pub use references::{
    CanonicalReference, CanonicalReferenceError, LockedReference, WeakConcurrentCollection,
    WeakIter,
};
pub use tick_guard::{
    GuardSeverity, TickCheckContext, TickDiagnostic, TickGuard, TickGuardError, TickLogCause,
    TickLogLevel, TickThread,
};

use std::cmp::Ordering;
use std::fmt::{self, Write};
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

#[derive(Clone, Debug, Default)]
pub struct StringSuggestionProvider(Vec<String>);

impl StringSuggestionProvider {
    pub fn new<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self(values.into_iter().map(Into::into).collect())
    }

    pub fn suggestions(&self, remaining: &str) -> Vec<&str> {
        let remaining_lower = remaining.to_lowercase();
        let mut unique = std::collections::HashSet::new();
        let mut matches: Vec<_> = self
            .0
            .iter()
            .map(String::as_str)
            .filter(|value| {
                let value_lower = value.to_lowercase();
                value != &remaining
                    && (value_lower.starts_with(&remaining_lower)
                        || value_lower.match_indices('_').any(|(index, _)| {
                            value_lower[index + 1..].starts_with(&remaining_lower)
                        }))
                    && unique.insert(*value)
            })
            .collect();
        matches.sort_by_cached_key(|value| value.to_lowercase());
        matches
    }
}

pub struct CpuInfoReport;

impl CpuInfoReport {
    pub fn is_linux() -> bool {
        cfg!(target_os = "linux")
    }

    pub fn gather_cpu_report() -> io::Result<String> {
        if !Self::is_linux() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "CPU topology report requires Linux",
            ));
        }
        let cpuinfo = fs::read_to_string("/proc/cpuinfo")?;
        let count = std::thread::available_parallelism()?;
        Ok(Self::format_report(
            &cpuinfo,
            Path::new("/sys/devices/system/cpu"),
            count.get(),
        ))
    }

    pub fn format_report(cpuinfo: &str, sys_cpu: &Path, processors: usize) -> String {
        let model = cpuinfo
            .lines()
            .find(|line| line.starts_with("model name"))
            .and_then(|line| line.split_once(": "))
            .map_or("", |(_, model)| model);
        let mut out = format!(
            "CPU Model: {model}\n====================================\nCPU   CORE   SOCKET  L1d:L1i:L2:L3\n"
        );
        for cpu in 0..processors {
            let root = sys_cpu.join(format!("cpu{cpu}"));
            let core = read_line(&root.join("topology/core_id"))
                .and_then(|value| value.parse().ok())
                .unwrap_or(cpu as i32);
            let socket = read_line(&root.join("topology/physical_package_id"))
                .and_then(|value| value.parse::<i32>().ok())
                .unwrap_or(0);
            let caches = [
                ("Data", None),
                ("Instruction", None),
                ("Unified", Some("2")),
                ("Unified", Some("3")),
            ];
            let ids = caches.map(|(kind, level)| {
                (0..8)
                    .find_map(|index| {
                        let cache = root.join(format!("cache/index{index}"));
                        let matches = read_line(&cache.join("type")).as_deref() == Some(kind)
                            && level.is_none_or(|level| {
                                read_line(&cache.join("level")).as_deref() == Some(level)
                            });
                        matches.then(|| {
                            read_line(&cache.join("id")).unwrap_or_else(|| index.to_string())
                        })
                    })
                    .unwrap_or_else(|| "?".into())
            });
            let [l1d, l1i, l2, l3] = ids;
            writeln!(out, "{cpu:<5} {core:<6} {socket:<7} {l1d}:{l1i}:{l2}:{l3}")
                .expect("writing to String");
        }
        out
    }
}

fn read_line(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .next()
        .map(|line| line.trim().to_owned())
}

pub type Rgb = [u8; 3];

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
        let seed = i64::from(x.wrapping_mul(3_129_871))
            ^ i64::from(z).wrapping_mul(116_129_781)
            ^ i64::from(y);
        let seed = seed
            .wrapping_mul(seed)
            .wrapping_mul(42_317_861)
            .wrapping_add(seed.wrapping_mul(11))
            >> 16;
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

    pub fn remove_directory_contents_if(
        directory: &Path,
        mut predicate: impl FnMut(&Path) -> bool,
    ) -> io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_file() && predicate(&path) {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub fn gradient(text: &str, colors: &[Rgb]) -> Result<Vec<(char, Rgb)>, &'static str> {
        if colors.len() < 2 {
            return Err("Gradients must have at least two colors");
        }
        let sector_length = text.encode_utf16().count() / (colors.len() - 1);
        if sector_length == 0 {
            return Ok(text.chars().map(|ch| (ch, [0; 3])).collect());
        }
        let step = 1.0 / sector_length as f32;
        let mut color = 0;
        let mut index = 0;
        Ok(text
            .chars()
            .map(|ch| {
                let mut rgb = [0; 3];
                for _ in 0..ch.len_utf16() {
                    if step * index as f32 > 1.0 {
                        color += 1;
                        index = 0;
                    }
                    let factor = step * index as f32;
                    index += 1;
                    let (first, second) =
                        (colors[color], colors[(color + 1).min(colors.len() - 1)]);
                    rgb = std::array::from_fn(|channel| {
                        let first = f32::from(first[channel]);
                        (first + factor * (f32::from(second[channel]) - first)).round() as u8
                    });
                }
                (ch, rgb)
            })
            .collect())
    }

    pub fn world_name(dimension: &str) -> String {
        let (namespace, path) = dimension
            .split_once(':')
            .unwrap_or(("minecraft", dimension));
        let path = path.replace('/', "_");
        if namespace.eq_ignore_ascii_case("minecraft") {
            path
        } else {
            format!("{namespace}_{path}")
        }
    }

    pub fn capitalize(text: &str) -> String {
        let mut chars = text.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    }

    pub fn snake_to_camel_case(text: &str) -> String {
        let mut parts = text.split('_');
        let mut result = parts.next().unwrap_or_default().to_lowercase();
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
            return format!("{nanos}.00ns");
        }
        if nanos < 1_000_000_000 {
            return format!("{:.2}ms", nanos as f64 / 1_000_000.0);
        }
        let seconds = nanos as f64 / 1_000_000_000.0;
        if seconds < 60.0 {
            return format!("{seconds:.2}s");
        }
        let (unit, scale) = time_unit(seconds);
        let value = seconds / scale as f64;
        format!("{value:.2} {unit}{}", if value == 1.0 { "" } else { "s" })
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

    pub fn is_flag_enabled(value: Option<&str>) -> bool {
        value.is_some_and(|value| value.is_empty() || value.eq_ignore_ascii_case("true"))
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
