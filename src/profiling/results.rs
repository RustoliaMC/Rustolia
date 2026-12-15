use super::time::monotonic_nanos;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

pub const PATH_SEPARATOR: char = '\u{1e}';

pub fn demangle_path(path: &str) -> String {
    path.replace(PATH_SEPARATOR, ".")
}

pub(super) fn java_bucket(hash: i32, entries: usize) -> usize {
    let capacity = entries
        .saturating_mul(4)
        .div_ceil(3)
        .next_power_of_two()
        .max(16);
    let hash = hash as u32;
    (hash ^ (hash >> 16)) as usize & (capacity - 1)
}

pub(super) fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0_i32, |hash, c| {
        hash.wrapping_mul(31).wrapping_add(i32::from(c))
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResultField {
    pub name: String,
    pub percentage: f64,
    pub global_percentage: f64,
    pub count: i64,
}

impl ResultField {
    pub fn color(&self) -> i32 {
        (java_hash(&self.name) & 11_184_810) - 12_303_292
    }
}

/// Java's counter table iterates occupied slots from back to front.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    slots: Vec<Option<(String, i64)>>,
    len: usize,
}

impl Counters {
    fn slot(&self, key: &str) -> usize {
        let hash = (java_hash(key) as u32).wrapping_mul(0x9e37_79b9);
        let mask = self.slots.len() - 1;
        let mut slot = (hash ^ (hash >> 16)) as usize & mask;
        while self.slots[slot]
            .as_ref()
            .is_some_and(|(name, _)| name != key)
        {
            slot = (slot + 1) & mask;
        }
        slot
    }

    pub fn add(&mut self, key: &str, amount: i64) {
        if self.slots.is_empty() {
            self.slots.resize_with(32, || None);
        }
        let slot = self.slot(key);
        if let Some((_, value)) = &mut self.slots[slot] {
            *value = value.wrapping_add(amount);
        } else {
            self.slots[slot] = Some((key.to_owned(), amount));
            self.len += 1;
            if self.len > self.slots.len() * 3 / 4 {
                let new = vec![None; self.slots.len() * 2];
                for (key, value) in std::mem::replace(&mut self.slots, new)
                    .into_iter()
                    .rev()
                    .flatten()
                {
                    let slot = self.slot(&key);
                    self.slots[slot] = Some((key, value));
                }
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<i64> {
        if self.slots.is_empty() {
            return None;
        }
        self.slots[self.slot(key)].as_ref().map(|(_, value)| *value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, i64)> {
        self.slots
            .iter()
            .rev()
            .flatten()
            .map(|(key, value)| (key.as_str(), *value))
    }
}

#[derive(Clone, Debug)]
pub struct ProfilerPathEntry {
    pub duration: i64,
    pub max_duration: i64,
    pub min_duration: i64,
    pub count: i64,
    pub counters: Counters,
}

impl Default for ProfilerPathEntry {
    fn default() -> Self {
        Self {
            duration: 0,
            max_duration: i64::MIN,
            min_duration: i64::MAX,
            count: 0,
            counters: Counters::default(),
        }
    }
}

pub trait ProfileResults: Send + Sync {
    fn times(&self, path: &str) -> Vec<ResultField>;
    fn start_time_nano(&self) -> i64;
    fn end_time_nano(&self) -> i64;
    fn start_time_ticks(&self) -> i32;
    fn end_time_ticks(&self) -> i32;
    fn profiler_results(&self) -> String;
    fn is_empty(&self) -> bool {
        false
    }
    fn write_report(&self, file: &Path) -> io::Result<()>;
    fn save_results(&self, file: &Path) -> bool {
        self.write_report(file).is_ok()
    }
    fn nano_duration(&self) -> i64 {
        self.end_time_nano().wrapping_sub(self.start_time_nano())
    }
    fn tick_duration(&self) -> i32 {
        self.end_time_ticks().wrapping_sub(self.start_time_ticks())
    }
}

pub struct EmptyProfileResults;

impl ProfileResults for EmptyProfileResults {
    fn is_empty(&self) -> bool {
        true
    }
    fn times(&self, _: &str) -> Vec<ResultField> {
        Vec::new()
    }
    fn start_time_nano(&self) -> i64 {
        0
    }
    fn end_time_nano(&self) -> i64 {
        0
    }
    fn start_time_ticks(&self) -> i32 {
        0
    }
    fn end_time_ticks(&self) -> i32 {
        0
    }
    fn profiler_results(&self) -> String {
        String::new()
    }
    fn write_report(&self, _: &Path) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::NotFound, "empty profile"))
    }
}

#[derive(Clone, Debug)]
pub struct FilledProfileResults {
    entries: BTreeMap<String, ProfilerPathEntry>,
    start_nanos: i64,
    start_ticks: i32,
    end_nanos: i64,
    end_ticks: i32,
}

impl FilledProfileResults {
    pub fn new(
        entries: BTreeMap<String, ProfilerPathEntry>,
        start_nanos: i64,
        start_ticks: i32,
        end_nanos: i64,
        end_ticks: i32,
    ) -> Self {
        Self {
            entries,
            start_nanos,
            start_ticks,
            end_nanos,
            end_ticks,
        }
    }

    pub fn entry(&self, path: &str) -> Option<&ProfilerPathEntry> {
        self.entries.get(path)
    }

    fn append_profiler_results(&self, out: &mut String, depth: usize, path: &str) -> bool {
        let ticks = self.tick_duration();
        if let Some(entry) = self.entry(path) {
            for (id, value) in entry.counters.iter() {
                if ticks == 0 {
                    return false;
                }
                indent(out, depth);
                writeln!(out, "#{id} {value}/{}", value.wrapping_div(ticks.into())).unwrap();
            }
        }

        let times = self.times(path);
        if times.len() >= 3 {
            for result in &times[1..] {
                indent(out, depth);
                writeln!(
                    out,
                    "{}({}/{}) - {}%/{}%",
                    result.name,
                    result.count,
                    decimal((result.count as f32 / ticks as f32) as f64, 0),
                    decimal(result.percentage, 2),
                    decimal(result.global_percentage, 2)
                )
                .unwrap();
                if result.name != "unspecified"
                    && !self.append_profiler_results(
                        out,
                        depth + 1,
                        &format!("{path}{PATH_SEPARATOR}{}", result.name),
                    )
                {
                    out.push_str("[[ EXCEPTION java.lang.ArithmeticException: / by zero ]]");
                }
            }
        }
        true
    }

    /// Renders a saved report with the supplied Canvas header comment.
    pub fn report_with_comment(&self, comment: &str) -> io::Result<String> {
        let nanos = self.nano_duration();
        let ticks = self.tick_duration();
        let tps = decimal((ticks as f32 / (nanos as f32 / 1e9_f32)) as f64, 2);
        let mut out = format!(
            "---- Minecraft Profiler Results ----\n// {comment}\n---- DO NOT REPORT TO PAPER/FOLIA, REPORT TO CANVAS INSTEAD ----\n\nVersion: 26.3\nTime span: {} ms\nTick span: {ticks} ticks\n// This is approximately {tps} ticks per second. It should be 20 ticks per second\n\n--- BEGIN PROFILE DUMP ---\n\n",
            nanos / 1_000_000
        );
        if !self.append_profiler_results(&mut out, 0, "root") {
            return Err(invalid_counters());
        }
        out.push_str("--- END PROFILE DUMP ---\n\n");

        let mut counters = BTreeMap::<&str, CounterCollector>::new();
        let mut entries: Vec<_> = self.entries.iter().collect();
        entries.sort_by_key(|(path, _)| java_bucket(java_hash(path), self.entries.len()));
        for (path, entry) in entries {
            for (name, value) in entry.counters.iter() {
                counters
                    .entry(name)
                    .or_default()
                    .add(path.split(PATH_SEPARATOR), value);
            }
        }
        if !counters.is_empty() {
            if ticks == 0 {
                return Err(invalid_counters());
            }
            out.push_str("--- BEGIN COUNTER DUMP ---\n\n");
            for (name, counter) in counters {
                writeln!(out, "-- Counter: {name} --").unwrap();
                counter
                    .children
                    .get("root")
                    .ok_or_else(invalid_counters)?
                    .1
                    .append(&mut out, 0, "root", i64::from(ticks));
                out.push_str("\n\n");
            }
            out.push_str("--- END COUNTER DUMP ---\n\n");
        }
        Ok(out)
    }
}

impl ProfileResults for FilledProfileResults {
    fn times(&self, path: &str) -> Vec<ResultField> {
        let mut global = self.entry("root").map_or(0, |entry| entry.duration);
        let (own_time, count) = self
            .entry(path)
            .map_or((0, 0), |entry| (entry.duration, entry.count));
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}{PATH_SEPARATOR}")
        };
        let children = self
            .entries
            .range(prefix.clone()..)
            .take_while(|(key, _)| key.starts_with(&prefix))
            .filter_map(|(key, entry)| {
                let name = &key[prefix.len()..];
                // Canvas's indexOf starts one character past the prefix.
                (!name.is_empty()
                    && name
                        .as_bytes()
                        .get(1..)
                        .is_some_and(|tail| !tail.contains(&(PATH_SEPARATOR as u8))))
                .then_some((name, entry))
            });
        let child_time = children
            .clone()
            .fold(0_i64, |sum, (_, entry)| sum.wrapping_add(entry.duration));
        let total = child_time.max(own_time);
        global = global.max(total);
        let field = |name: &str, duration: f64, count| ResultField {
            name: name.to_owned(),
            percentage: duration * 100.0 / total as f64,
            global_percentage: duration * 100.0 / global as f64,
            count,
        };
        let mut times: Vec<_> = children
            .map(|(name, entry)| field(name, entry.duration as f64, entry.count))
            .collect();
        if total as f32 > child_time as f32 {
            times.push(field(
                "unspecified",
                (total as f32 - child_time as f32) as f64,
                count,
            ));
        }
        times.sort_by(|a, b| match b.percentage.partial_cmp(&a.percentage) {
            Some(order) if order != Ordering::Equal => order,
            _ => b.name.encode_utf16().cmp(a.name.encode_utf16()),
        });
        times.insert(
            0,
            ResultField {
                name: path.to_owned(),
                percentage: 100.0,
                global_percentage: total as f64 * 100.0 / global as f64,
                count,
            },
        );
        times
    }

    fn start_time_nano(&self) -> i64 {
        self.start_nanos
    }
    fn end_time_nano(&self) -> i64 {
        self.end_nanos
    }
    fn start_time_ticks(&self) -> i32 {
        self.start_ticks
    }
    fn end_time_ticks(&self) -> i32 {
        self.end_ticks
    }

    fn profiler_results(&self) -> String {
        let mut out = String::new();
        assert!(
            self.append_profiler_results(&mut out, 0, "root"),
            "counter average with zero ticks"
        );
        out
    }

    fn write_report(&self, file: &Path) -> io::Result<()> {
        let comment = COMMENTS[monotonic_nanos() as usize % COMMENTS.len()];
        let report = self.report_with_comment(comment)?;
        if let Some(parent) = file.parent().filter(|path| !path.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::write(file, report)
    }
}

fn invalid_counters() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid profiler counter tree or tick count",
    )
}

fn indent(out: &mut String, depth: usize) {
    write!(out, "[{depth:02}] ").unwrap();
    for _ in 0..depth {
        out.push_str("|   ");
    }
}

fn decimal(value: f64, places: usize) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_owned();
    }
    // Formatter rounds decimal halfway cases away from zero.
    let positive = value.abs().to_string();
    let (integer, fraction) = positive.split_once('.').unwrap_or((&positive, ""));
    let mut digits = integer.to_owned();
    for index in 0..places {
        digits.push(fraction.as_bytes().get(index).copied().unwrap_or(b'0') as char);
    }
    if fraction
        .as_bytes()
        .get(places)
        .is_some_and(|digit| *digit >= b'5')
        && let Some(number) = digits
            .parse::<u128>()
            .ok()
            .and_then(|number| number.checked_add(1))
    {
        digits = format!("{:0width$}", number, width = digits.len());
    }
    if places > 0 {
        digits.insert(digits.len() - places, '.');
    }
    if value.is_sign_negative() {
        digits.insert(0, '-');
    }
    digits
}

#[derive(Default)]
struct CounterCollector {
    own: i64,
    total: i64,
    children: BTreeMap<String, (usize, Self)>,
}

impl CounterCollector {
    fn add<'a>(&mut self, mut path: impl Iterator<Item = &'a str>, value: i64) {
        self.total = self.total.wrapping_add(value);
        if let Some(segment) = path.next() {
            let position = self.children.len();
            self.children
                .entry(segment.to_owned())
                .or_insert_with(|| (position, Self::default()))
                .1
                .add(path, value);
        } else {
            self.own = self.own.wrapping_add(value);
        }
    }

    fn append(&self, out: &mut String, depth: usize, name: &str, ticks: i64) {
        indent(out, depth);
        writeln!(
            out,
            "{name} total:{}/{} average: {}/{}",
            self.own,
            self.total,
            self.own.wrapping_div(ticks),
            self.total.wrapping_div(ticks)
        )
        .unwrap();
        let mut children: Vec<_> = self.children.iter().collect();
        children.sort_by_key(|(name, (position, counter))| {
            (
                std::cmp::Reverse(counter.total),
                java_bucket(java_hash(name), self.children.len()),
                *position,
            )
        });
        for (name, (_, child)) in children {
            child.append(out, depth + 1, name, ticks);
        }
    }
}

const COMMENTS: &[&str] = &[
    "I'd Rather Be Surfing",
    "Shiny numbers!",
    "Am I not running fast enough? :(",
    "I'm working as hard as I can!",
    "Will I ever be good enough for you? :(",
    "Speedy. Zoooooom!",
    "Hello world",
    "40% better than a crash report.",
    "Now with extra numbers",
    "Now with less numbers",
    "Now with the same numbers",
    "You should add flames to things, it makes them go faster!",
    "Do you feel the need for... optimization?",
    "*cracks redstone whip*",
    "Maybe if you treated it better then it'll have more motivation to work faster! Poor server.",
];
