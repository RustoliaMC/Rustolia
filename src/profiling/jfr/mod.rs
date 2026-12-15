//! Native flight recording with Canvas event timing and summaries.
//! Recording files contain JSON event data for the native parser.
pub mod callback;
pub mod events;
pub mod parse;
pub mod serialize;
pub mod stats;

use super::NanoSource;
use super::time::{epoch_nanos, filename_date};
use callback::ProfiledDuration;
use events::*;
use parse::JfrStatsParser;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Instant, SystemTime};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    Client,
    Server,
}

impl Environment {
    pub fn from_dedicated(dedicated: bool) -> Self {
        if dedicated {
            Self::Server
        } else {
            Self::Client
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Server => "server",
        }
    }
}

pub trait JvmProfiler {
    fn start(&self, environment: Environment) -> bool;
    fn stop(&self) -> io::Result<PathBuf>;
    fn is_running(&self) -> bool;
    fn is_available(&self) -> bool;
    fn on_server_tick(&self, average_tick_ms: f32);
    fn on_client_tick(&self, fps: i32);
    fn on_packet_sent(&self, packet: PacketEvent);
    fn on_packet_received(&self, packet: PacketEvent);
    fn on_region_file_read(&self, event: ChunkRegionIoEvent);
    fn on_region_file_write(&self, event: ChunkRegionIoEvent);
    fn on_world_loaded_started(&self) -> Option<ProfiledDuration>;
    fn on_chunk_generate(&self, event: ChunkGenerationEvent) -> Option<ProfiledDuration>;
    fn on_structure_generate(&self, event: StructureGenerationEvent) -> Option<ProfiledDuration>;
}

pub struct NoOpProfiler;

impl JvmProfiler for NoOpProfiler {
    fn start(&self, _: Environment) -> bool {
        false
    }
    fn stop(&self) -> io::Result<PathBuf> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "flight recorder unavailable",
        ))
    }
    fn is_running(&self) -> bool {
        false
    }
    fn is_available(&self) -> bool {
        false
    }
    fn on_server_tick(&self, _: f32) {}
    fn on_client_tick(&self, _: i32) {}
    fn on_packet_sent(&self, _: PacketEvent) {}
    fn on_packet_received(&self, _: PacketEvent) {}
    fn on_region_file_read(&self, _: ChunkRegionIoEvent) {}
    fn on_region_file_write(&self, _: ChunkRegionIoEvent) {}
    fn on_world_loaded_started(&self) -> Option<ProfiledDuration> {
        Some(ProfiledDuration::new(|_| {}))
    }
    fn on_chunk_generate(&self, _: ChunkGenerationEvent) -> Option<ProfiledDuration> {
        None
    }
    fn on_structure_generate(&self, _: StructureGenerationEvent) -> Option<ProfiledDuration> {
        Some(ProfiledDuration::new(|_| {}))
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Recording {
    pub environment: Environment,
    pub events: Vec<RecordedEvent>,
}

struct Session {
    path: PathBuf,
    recording: Recording,
    next_tick_sample: i64,
    next_network_sample: i64,
    network: BTreeMap<String, (i64, NetworkSummaryEvent)>,
}

impl Session {
    fn push(&mut self, start_nanos: i64, end_nanos: i64, event: Event) {
        self.recording.events.push(RecordedEvent {
            start_nanos,
            end_nanos,
            event,
        });
    }

    fn poll(&mut self, now: i64, fps: i32, average_tick_ms: f32) {
        if now >= self.next_tick_sample {
            self.push(now, now, Event::ClientFps(ClientFpsEvent { fps }));
            self.push(
                now,
                now,
                Event::ServerTickTime(ServerTickTimeEvent::from_millis(average_tick_ms)),
            );
            self.next_tick_sample = now.saturating_add(1_000_000_000);
        }
        if now >= self.next_network_sample {
            for (_, (start, event)) in std::mem::take(&mut self.network) {
                self.push(start, now, Event::NetworkSummary(event));
            }
            self.next_network_sample = now.saturating_add(10_000_000_000);
        }
    }
}

struct State {
    session: Option<Session>,
    generation: u64,
    fps: i32,
    average_tick_ms: f32,
}

#[derive(Clone)]
pub struct JfrProfiler {
    state: Arc<Mutex<State>>,
    clock: NanoSource,
    directory: PathBuf,
}

impl Default for JfrProfiler {
    fn default() -> Self {
        let origin = Instant::now();
        let epoch = epoch_nanos(SystemTime::now());
        Self::new(
            "debug",
            Arc::new(move || epoch.saturating_add(origin.elapsed().as_nanos() as i64)),
        )
    }
}

impl JfrProfiler {
    pub fn new(directory: impl Into<PathBuf>, epoch_nanos: NanoSource) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                session: None,
                generation: 0,
                fps: 0,
                average_tick_ms: 0.0,
            })),
            clock: epoch_nanos,
            directory: directory.into(),
        }
    }

    pub fn instance() -> &'static Self {
        static INSTANCE: LazyLock<JfrProfiler> = LazyLock::new(JfrProfiler::default);
        &INSTANCE
    }

    pub fn start_at(&self, environment: Environment, path: PathBuf) -> io::Result<bool> {
        let mut state = self.state.lock().unwrap();
        if state.session.is_some() {
            return Ok(false);
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let now = (self.clock)();
        state.generation = state.generation.wrapping_add(1);
        state.session = Some(Session {
            path,
            recording: Recording {
                environment,
                events: Vec::new(),
            },
            next_tick_sample: now.saturating_add(1_000_000_000),
            next_network_sample: now.saturating_add(10_000_000_000),
            network: BTreeMap::new(),
        });
        Ok(true)
    }

    fn update(&self, apply: impl FnOnce(&mut State, i64)) {
        let mut state = self.state.lock().unwrap();
        let now = (self.clock)();
        let State {
            fps,
            average_tick_ms,
            session,
            ..
        } = &mut *state;
        if let Some(session) = session {
            session.poll(now, *fps, *average_tick_ms);
            apply(&mut state, now);
        }
    }

    /// Call from the host's periodic loop when there is no other recorder activity.
    pub fn poll_periodic(&self) {
        self.update(|_, _| {});
    }

    /// Accepts native runtime stats as well as Minecraft events.
    pub fn record(&self, event: RecordedEvent) {
        self.update(|state, _| state.session.as_mut().unwrap().recording.events.push(event));
    }

    fn instant(&self, event: Event) {
        self.update(|state, now| state.session.as_mut().unwrap().push(now, now, event));
    }

    fn timed(
        &self,
        event: impl FnOnce(bool) -> Event + Send + 'static,
    ) -> Option<ProfiledDuration> {
        let (start, generation) = {
            let state = self.state.lock().unwrap();
            state.session.as_ref()?;
            ((self.clock)(), state.generation)
        };
        let profiler = self.clone();
        Some(ProfiledDuration::new(move |success| {
            profiler.update(|state, now| {
                if state.generation == generation {
                    state
                        .session
                        .as_mut()
                        .unwrap()
                        .push(start, now.max(start), event(success));
                }
            })
        }))
    }

    fn packet(&self, packet: PacketEvent, sent: bool) {
        self.update(|state, now| {
            let session = state.session.as_mut().unwrap();
            let (_, aggregation) = session
                .network
                .entry(packet.remote_address.clone())
                .or_insert_with(|| {
                    (
                        now,
                        NetworkSummaryEvent {
                            remote_address: packet.remote_address.clone(),
                            ..NetworkSummaryEvent::default()
                        },
                    )
                });
            let event = if sent {
                aggregation.track_sent_packet(packet.bytes);
                Event::PacketSent(PacketSentEvent(packet))
            } else {
                aggregation.track_received_packet(packet.bytes);
                Event::PacketReceived(PacketReceivedEvent(packet))
            };
            session.push(now, now, event);
        });
    }
}

impl JvmProfiler for JfrProfiler {
    fn start(&self, environment: Environment) -> bool {
        let date = filename_date(SystemTime::now());
        self.start_at(
            environment,
            self.directory
                .join(format!("{}-{date}.jfr.json", environment.description())),
        )
        .unwrap_or(false)
    }

    fn stop(&self) -> io::Result<PathBuf> {
        let path = {
            let mut state = self.state.lock().unwrap();
            let State {
                fps,
                average_tick_ms,
                session,
                ..
            } = &mut *state;
            let session = session
                .as_mut()
                .ok_or_else(|| io::Error::other("Not currently profiling"))?;
            session.poll((self.clock)(), *fps, *average_tick_ms);
            let parent = session
                .path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let mut output = tempfile::NamedTempFile::new_in(parent)?;
            {
                let mut file = BufWriter::new(output.as_file_mut());
                serde_json::to_writer(&mut file, &session.recording)?;
                file.flush()?;
            }
            output.persist(&session.path).map_err(|error| error.error)?;
            let path = session.path.clone();
            state.session = None;
            path
        };
        if let Err(error) = SummaryReporter::recording_stopped(&path) {
            eprintln!("Failed to output flight recording report: {error}");
        }
        Ok(path)
    }

    fn is_running(&self) -> bool {
        self.state.lock().unwrap().session.is_some()
    }
    fn is_available(&self) -> bool {
        true
    }

    fn on_server_tick(&self, average_tick_ms: f32) {
        self.update(|state, _| state.average_tick_ms = average_tick_ms);
    }
    fn on_client_tick(&self, fps: i32) {
        self.update(|state, _| state.fps = fps);
    }
    fn on_packet_sent(&self, packet: PacketEvent) {
        self.packet(packet, true);
    }
    fn on_packet_received(&self, packet: PacketEvent) {
        self.packet(packet, false);
    }
    fn on_region_file_read(&self, event: ChunkRegionIoEvent) {
        self.instant(Event::ChunkRegionRead(ChunkRegionReadEvent(event)));
    }
    fn on_region_file_write(&self, event: ChunkRegionIoEvent) {
        self.instant(Event::ChunkRegionWrite(ChunkRegionWriteEvent(event)));
    }
    fn on_world_loaded_started(&self) -> Option<ProfiledDuration> {
        self.timed(|_| Event::WorldLoadFinished(WorldLoadFinishedEvent {}))
    }
    fn on_chunk_generate(&self, event: ChunkGenerationEvent) -> Option<ProfiledDuration> {
        self.timed(move |_| Event::ChunkGeneration(event))
    }
    fn on_structure_generate(
        &self,
        mut event: StructureGenerationEvent,
    ) -> Option<ProfiledDuration> {
        self.timed(move |success| {
            event.success = success;
            Event::StructureGeneration(event)
        })
    }
}

pub struct Percentiles;

impl Percentiles {
    pub const DEFAULT_INDEXES: [u8; 4] = [99, 90, 75, 50];

    pub fn evaluate(dataset: &[f64]) -> Vec<(u8, f64)> {
        if dataset.is_empty() {
            return Vec::new();
        }
        if dataset.iter().any(|value| value.is_nan()) {
            return Self::DEFAULT_INDEXES
                .into_iter()
                .map(|p| (p, f64::NAN))
                .collect();
        }
        let mut sorted = dataset.to_vec();
        sorted.sort_by(f64::total_cmp);
        Self::DEFAULT_INDEXES
            .into_iter()
            .map(|percentile| {
                let position = usize::from(percentile) * (sorted.len() - 1);
                let index = position / 100;
                let remainder = position % 100;
                let low = sorted[index];
                let result = if remainder == 0 {
                    low
                } else {
                    let high = sorted[index + 1];
                    if low == f64::NEG_INFINITY {
                        if high == f64::INFINITY {
                            f64::NAN
                        } else {
                            f64::NEG_INFINITY
                        }
                    } else if high == f64::INFINITY {
                        f64::INFINITY
                    } else {
                        low + (high - low) * remainder as f64 / 100.0
                    }
                };
                (percentile, result)
            })
            .collect()
    }

    pub fn evaluate_i64(dataset: &[i64]) -> Vec<(u8, f64)> {
        Self::evaluate(&dataset.iter().map(|v| *v as f64).collect::<Vec<_>>())
    }

    pub fn evaluate_i32(dataset: &[i32]) -> Vec<(u8, f64)> {
        Self::evaluate(&dataset.iter().map(|v| f64::from(*v)).collect::<Vec<_>>())
    }
}

pub struct SummaryReporter;

impl SummaryReporter {
    pub fn recording_stopped(recording: &Path) -> io::Result<PathBuf> {
        let filename = recording
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let stem = filename.split(".jfr").next().unwrap_or_default();
        let path = recording.with_file_name(format!("jfr-report-{stem}.json"));
        let stats = JfrStatsParser::parse(recording)?;
        fs::write(&path, stats.as_json())?;
        Ok(path)
    }
}
