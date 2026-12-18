//! Compatibility markers, console, metrics, scheduler reporting and GUI state.

use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Write},
    path::{Path, PathBuf},
};

use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default)]
#[deprecated(note = "Paper compatibility marker")]
pub struct PaperConfig;

#[derive(Clone, Copy, Debug, Default)]
#[deprecated(note = "Paper compatibility marker")]
pub struct PaperWorldConfig;

pub struct ServerSchedulerReportingWrapper<T> {
    pub internal_task: T,
}

pub enum TaskFailure<E> {
    Propagate(E),
    Report(E),
}

impl<T> ServerSchedulerReportingWrapper<T> {
    pub fn run<E>(
        &mut self,
        execute: impl FnOnce(&mut T) -> Result<(), TaskFailure<E>>,
        report: impl FnOnce(&T, &E),
    ) -> Result<(), E> {
        match execute(&mut self.internal_task) {
            Ok(()) => Ok(()),
            Err(TaskFailure::Report(failure)) => {
                report(&self.internal_task, &failure);
                Ok(())
            }
            Err(TaskFailure::Propagate(failure)) => {
                report(&self.internal_task, &failure);
                Err(failure)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncLoadInformation {
    pub times: u64,
    pub coordinates: BTreeMap<[i32; 2], u64>,
}

#[derive(Clone, Debug, Default)]
pub struct SyncLoadFinder {
    pub enabled: bool,
    worlds: BTreeMap<String, BTreeMap<Vec<String>, SyncLoadInformation>>,
}

impl SyncLoadFinder {
    pub fn clear(&mut self) {
        self.worlds.clear();
    }

    pub fn remove_world(&mut self, world: &str) {
        self.worlds.remove(world);
    }

    pub fn log_sync_load(
        &mut self,
        world: &str,
        coordinates: [i32; 2],
        stacktrace: impl FnOnce() -> Vec<String>,
    ) {
        if !self.enabled {
            return;
        }
        let entry = self
            .worlds
            .entry(world.into())
            .or_default()
            .entry(stacktrace())
            .or_default();
        entry.times = entry.times.saturating_add(1);
        let count = entry.coordinates.entry(coordinates).or_default();
        *count = count.saturating_add(1);
    }

    pub fn serialize(&self) -> Value {
        let worlds: Vec<_> = self
            .worlds
            .iter()
            .map(|(key, traces)| {
                let mut traces: Vec<_> = traces.iter().collect();
                traces.sort_by_key(|(_, information)| std::cmp::Reverse(information.times));
                let stacktraces: Vec<_> = traces.into_iter().map(|(trace, information)| {
                let coordinates: Vec<_> = information.coordinates.iter()
                    .map(|([x, z], count)| format!("({x},{z}): {count}")).collect();
                json!({"times": information.times, "stacktrace": trace, "coordinates": coordinates})
            }).collect();
                json!({"key": key, "stacktraces": stacktraces})
            })
            .collect();
        json!({"worlds": worlds})
    }
}

pub trait ConsoleServer {
    fn is_running(&self) -> bool;
    fn is_stopped(&self) -> bool;
    fn handle_console_input(&mut self, command: &str);
    fn illegal_console_character(&mut self, character: char);
    fn halt(&mut self, wait: bool);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperConsole {
    pub history_file: PathBuf,
    pub brigadier_highlighting: bool,
    pub brigadier_completions: bool,
}

impl PaperConsole {
    pub const APP_NAME: &str = "Paper";
    pub const COMPLETE_IN_WORD: bool = true;

    pub fn new(
        cache_dir: &Path,
        brigadier_highlighting: bool,
        brigadier_completions: bool,
    ) -> Self {
        Self {
            history_file: cache_dir.join("console_history"),
            brigadier_highlighting,
            brigadier_completions,
        }
    }
    pub fn is_running(server: &impl ConsoleServer) -> bool {
        !server.is_stopped() && server.is_running()
    }

    pub fn run_command(server: &mut impl ConsoleServer, command: &str) {
        for line in command.split(['\n', '\r']).filter(|line| !line.is_empty()) {
            if let Some(character) = line
                .chars()
                .find(|&character| character < ' ' || character == '\u{7f}' || character == '§')
            {
                server.illegal_console_character(character);
            } else {
                server.handle_console_input(line);
            }
        }
    }

    pub fn shutdown(server: &mut impl ConsoleServer) {
        server.halt(false);
    }
}

pub trait ConsoleOutput {
    type Component;
    fn deserialize_legacy(&self, message: &str) -> Self::Component;
    fn info(&mut self, message: Self::Component);
}

pub struct TerminalConsoleCommandSender;

impl TerminalConsoleCommandSender {
    pub fn send_raw_message(output: &mut impl ConsoleOutput, message: &str) {
        let message = output.deserialize_legacy(message);
        output.info(message);
    }
    pub fn send_message<O: ConsoleOutput>(output: &mut O, message: O::Component) {
        output.info(message);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphData {
    pub total: u64,
    pub free: u64,
    pub max: u64,
}

impl GraphData {
    pub fn used_memory(self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn used_percent(self) -> u8 {
        percent(self.used_memory(), self.max).min(100) as u8
    }
}

fn percent(value: u64, total: u64) -> u128 {
    (u128::from(value) * 100)
        .checked_div(u128::from(total))
        .unwrap_or(0)
}

pub struct GraphColor;

impl GraphColor {
    pub fn line(percent: u8) -> [u8; 4] {
        let [red, green] = if percent <= 50 {
            [0, 255]
        } else {
            let value = 510 - ((f32::from(percent.min(100) - 50) / 50.0) * 510.0) as u16;
            if value < 255 {
                [255, (f64::from(value).sqrt() * 16.0) as u8]
            } else {
                let value = value - 255;
                [(255 - value * value / 255) as u8, 255]
            }
        };
        [red / 2, green / 2, 0, 255]
    }

    pub fn fill(percent: u8) -> [u8; 4] {
        let [red, green, blue, _] = Self::line(percent);
        [red, green, blue, 125]
    }
}

pub struct RAMGraph {
    samples: VecDeque<GraphData>,
    tick: usize,
    running: bool,
}

impl Default for RAMGraph {
    fn default() -> Self {
        Self {
            samples: VecDeque::from(vec![GraphData::default(); Self::SAMPLES]),
            tick: 0,
            running: true,
        }
    }
}

impl RAMGraph {
    pub const SIZE: [usize; 2] = [350, 110];
    pub const SAMPLES: usize = 348;
    pub const REPAINT_MS: u64 = 50;

    pub fn update(&mut self, data: GraphData) {
        if self.running {
            self.samples.pop_front();
            self.samples.push_back(data);
            self.tick = (self.tick + 1) % 120;
        }
    }
    pub fn samples(&self) -> &VecDeque<GraphData> {
        &self.samples
    }
    pub fn minute_grid(&self, column: usize) -> bool {
        (column % 120 + self.tick).is_multiple_of(120)
    }
    pub fn sample_age_seconds(column: usize) -> Option<usize> {
        Some((Self::SAMPLES.checked_sub(column)?) / 2)
    }
    pub fn stop(&mut self) {
        self.running = false;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RAMDetails {
    pub lines: Vec<String>,
}

impl RAMDetails {
    pub const SIZE: [usize; 2] = [350, 100];

    pub fn update(&mut self, data: GraphData, average_tick_ns: u64, tps: [f64; 3]) {
        let mib = 1024 * 1024;
        let tps = tps.map(|tps| {
            format!(
                "{}{:.2}",
                if tps > 21.0 { "*" } else { "" },
                ((tps * 100.0).round() / 100.0).min(20.0)
            )
        });
        self.lines = vec![
            format!(
                "Memory use: {} mb ({}% free)",
                data.used_memory() / mib,
                percent(data.free, data.max)
            ),
            format!("Heap: {} / {} mb", data.total / mib, data.max / mib),
            format!("Avg tick: {:.3} ms", average_tick_ns as f64 / 1_000_000.0),
            format!("TPS from last 1m, 5m, 15m: {}", tps.join(", ")),
        ];
    }
}

#[derive(Default)]
pub struct GuiStatsComponent {
    pub graph: RAMGraph,
    pub details: RAMDetails,
}

impl GuiStatsComponent {
    pub const SIZE: [usize; 2] = [350, 200];
    pub const SAMPLE_MS: u64 = 500;
    pub fn update(&mut self, data: GraphData, average_tick_ns: u64, tps: [f64; 3]) {
        if self.graph.running {
            self.graph.update(data);
            self.details.update(data, average_tick_ns, tps);
        }
    }
    pub fn close(&mut self) {
        self.graph.stop();
    }
}

#[derive(Default)]
pub struct PaperServerGui {
    pub stats: GuiStatsComponent,
}

impl PaperServerGui {
    pub const TITLE: &str = "Minecraft server";
    pub const ONBOARDING_URL: &str = "https://docs.papermc.io/paper/next-steps";

    pub fn console_line(mut input: &str) -> String {
        let mut text = String::new();
        while let Some((before, rest)) = input.split_once("\x1b[") {
            text.push_str(before);
            if let Some(end) = rest.find(|c: char| !c.is_ascii_digit() && c != ';') {
                input = &rest[end + rest[end..].chars().next().map_or(0, char::len_utf8)..];
            } else {
                text.push_str("\x1b[");
                input = rest;
            }
        }
        text.push_str(input);
        text
    }
}

pub const METRICS_ENDPOINT: &str = "https://bstats.org/submitData/server-implementation";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChartValue {
    SimplePie(String),
    AdvancedPie(BTreeMap<String, i32>),
    DrilldownPie(BTreeMap<String, BTreeMap<String, i32>>),
    SingleLine(i32),
    MultiLine(BTreeMap<String, i32>),
    SimpleBar(BTreeMap<String, i32>),
    AdvancedBar(BTreeMap<String, Vec<i32>>),
}

impl ChartValue {
    fn data(self) -> Option<Value> {
        let values = match self {
            Self::SimplePie(text) => return (!text.is_empty()).then(|| json!({"value": text})),
            Self::SingleLine(count) => return (count != 0).then(|| json!({"value": count})),
            Self::AdvancedPie(mut values) | Self::MultiLine(mut values) => {
                values.retain(|_, count| *count != 0);
                json!(values)
            }
            Self::DrilldownPie(mut values) => {
                values.retain(|_, entries| !entries.is_empty());
                json!(values)
            }
            Self::SimpleBar(values) => json!(
                values
                    .into_iter()
                    .map(|(key, count)| (key, [count]))
                    .collect::<BTreeMap<_, _>>()
            ),
            Self::AdvancedBar(mut values) => {
                values.retain(|_, counts| !counts.is_empty());
                json!(values)
            }
        };
        (!values.as_object()?.is_empty()).then(|| json!({"values": values}))
    }
}

pub struct MetricsChart {
    id: String,
    collect: Box<dyn FnMut() -> Option<ChartValue> + Send>,
}

impl MetricsChart {
    pub fn new(
        id: impl Into<String>,
        collect: impl FnMut() -> Option<ChartValue> + Send + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            collect: Box::new(collect),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetricsHost {
    pub os_name: String,
    pub os_arch: String,
    pub os_version: String,
    pub cores: usize,
}

pub trait MetricsTransport {
    fn post_gzip_json(&mut self, url: &str, user_agent: &str, body: &[u8]) -> io::Result<()>;
}

pub struct Metrics {
    pub software: String,
    pub server_uuid: String,
    pub enabled: bool,
    pub log_failed_requests: bool,
    charts: Vec<MetricsChart>,
    initial: Option<u64>,
    periodic: Option<u64>,
}

pub type PaperMetrics = Metrics;

impl Metrics {
    pub const PERIOD_MS: u64 = 30 * 60 * 1000;

    /// Draws are elapsed milliseconds in the first (three minute) and second
    /// (thirty minute) jitter windows.
    pub fn new(
        software: String,
        server_uuid: String,
        now: u64,
        first_draw: u64,
        second_draw: u64,
    ) -> Self {
        let initial = now.saturating_add(180_000 + first_draw.min(179_999));
        Self {
            software,
            server_uuid,
            enabled: true,
            log_failed_requests: false,
            charts: Vec::new(),
            initial: Some(initial),
            periodic: initial.checked_add(second_draw.min(Self::PERIOD_MS - 1)),
        }
    }

    pub fn add_custom_chart(&mut self, chart: MetricsChart) {
        self.charts.push(chart);
    }

    pub fn payload(&mut self, host: &MetricsHost) -> Value {
        let charts: Vec<_> = self
            .charts
            .iter_mut()
            .filter_map(|chart| {
                (chart.collect)()?
                    .data()
                    .map(|data| json!({"chartId": chart.id, "data": data}))
            })
            .collect();
        json!({
            "serverUUID": self.server_uuid, "osName": host.os_name, "osArch": host.os_arch,
            "osVersion": host.os_version, "coreCount": host.cores,
            "plugins": [{"pluginName": self.software, "customCharts": charts}],
        })
    }

    /// Returns the number of due submissions. Missed periodic slots coalesce.
    pub fn take_due(&mut self, now: u64, stopped: bool) -> u8 {
        if !self.enabled || stopped {
            return 0;
        }
        let mut count = 0;
        if self.initial.is_some_and(|deadline| deadline <= now) {
            self.initial = None;
            count += 1;
        }
        if let Some(deadline) = self.periodic.filter(|&deadline| deadline <= now) {
            let remaining = Self::PERIOD_MS - (now - deadline) % Self::PERIOD_MS;
            self.periodic = now.checked_add(remaining);
            count += 1;
        }
        count
    }

    pub fn submit(
        &mut self,
        host: &MetricsHost,
        transport: &mut impl MetricsTransport,
    ) -> io::Result<()> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(self.payload(host).to_string().as_bytes())?;
        transport.post_gzip_json(METRICS_ENDPOINT, "MC-Server/1", &gzip.finish()?)
    }
}
