use super::jfr::events::*;
use super::jfr::parse::JfrStatsParser;
use super::jfr::stats::{CpuLoadStat, GcHeapStat, GcTiming};
use super::jfr::{Environment, JfrProfiler, JvmProfiler, Percentiles, Recording};
use super::metrics::recorder::{CollectorSource, MetricsRecorder};
use super::metrics::storage::{Deviations, RecordedDeviation};
use super::metrics::{
    ActiveMetricsRecorder, MetricCategory, MetricSampler, MetricsPersister, MetricsSamplerProvider,
    ServerMetricsSamplersProvider,
};
use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const SECOND: i64 = 1_000_000_000;

fn clock(start: i64) -> (Arc<AtomicI64>, NanoSource) {
    let time = Arc::new(AtomicI64::new(start));
    let source = time.clone();
    (time, Arc::new(move || source.load(Relaxed)))
}

#[test]
fn active_profiler_report_and_counter_hierarchy() {
    let (nanos, clock) = clock(0);
    let ticks = Arc::new(AtomicI32::new(0));
    let tick_count = ticks.clone();
    let profiler = Arc::new(ActiveProfiler::with_section_clock(
        clock.clone(),
        Arc::new(move || tick_count.load(Relaxed)),
        Arc::new(|| true),
        clock,
    ));

    {
        let _scope = Profiler::use_filler(profiler.clone());
        let filler = Profiler::get();
        filler.increment_counter("work", 2);
        {
            let _zone = Profiler::get().zone("phase");
            filler.mark_for_charting(MetricCategory::TickLoop);
            filler.increment_counter("work", 5);
            nanos.store(25_000_000, Relaxed);
            filler.push("nested");
            nanos.store(50_000_000, Relaxed);
            filler.pop();
            nanos.store(75_000_000, Relaxed);
        }
        nanos.store(100_000_000, Relaxed);
        ticks.store(1, Relaxed);
    }

    assert!(Profiler::get().is_inactive());
    Profiler::get().push_lazy(&|| panic!("inactive filler evaluated the name"));
    assert_eq!(
        profiler.charted_paths(),
        vec![("root\u{1e}phase".into(), MetricCategory::TickLoop)]
    );
    let phase = profiler.entry("root\u{1e}phase").unwrap();
    assert_eq!(
        (
            phase.count,
            phase.duration,
            phase.max_duration,
            phase.counters.get("work")
        ),
        (1, 75_000_000, 75_000_000, Some(5))
    );

    let results = profiler.snapshot();
    let times = results.times("root\u{1e}phase");
    assert_eq!(times[0].global_percentage, 75.0);
    assert_eq!(times[1].name, "unspecified");
    assert_eq!(times[1].global_percentage, 50.0);
    assert_eq!(times[2].global_percentage, 25.0);
    assert_eq!(
        results.profiler_results(),
        concat!(
            "[00] #work 2/2\n",
            "[00] phase(1/1) - 75.00%/75.00%\n",
            "[01] |   #work 5/5\n",
            "[01] |   unspecified(1/1) - 66.67%/50.00%\n",
            "[01] |   nested(1/1) - 33.33%/25.00%\n",
            "[00] unspecified(1/1) - 25.00%/25.00%\n",
        )
    );
    assert_eq!(
        results.report_with_comment("Shiny numbers!").unwrap(),
        format!(
            concat!(
                "---- Minecraft Profiler Results ----\n// Shiny numbers!\n",
                "---- DO NOT REPORT TO PAPER/FOLIA, REPORT TO CANVAS INSTEAD ----\n\n",
                "Version: 26.3\nTime span: 100 ms\nTick span: 1 ticks\n",
                "// This is approximately 10.00 ticks per second. It should be 20 ticks per second\n\n",
                "--- BEGIN PROFILE DUMP ---\n\n{}--- END PROFILE DUMP ---\n\n",
                "--- BEGIN COUNTER DUMP ---\n\n-- Counter: work --\n",
                "[00] root total:2/7 average: 2/7\n",
                "[01] |   phase total:5/5 average: 5/5\n\n\n--- END COUNTER DUMP ---\n\n"
            ),
            results.profiler_results()
        )
    );
}

#[test]
fn scopes_are_thread_local() {
    let (_, clock) = clock(0);
    let profiler = Arc::new(ActiveProfiler::new(
        clock,
        Arc::new(|| 0),
        Arc::new(|| true),
    ));
    let scope = Profiler::use_filler(profiler.clone());
    std::thread::spawn(|| assert!(Profiler::get().is_inactive()))
        .join()
        .unwrap();
    assert!(!Profiler::get().is_inactive());
    drop(scope);
    assert_eq!(profiler.entry("root").unwrap().count, 1);
}

#[test]
fn continuous_and_threshold_tick_profiler() {
    let (nanos, clock) = clock(0);
    let mut ongoing = ContinuousProfiler::new(clock.clone(), Arc::new(|| 7), Arc::new(|| true));
    assert!(!ongoing.is_enabled());
    assert!(ongoing.results().times("root").is_empty());
    ongoing.enable();
    for _ in 0..2 {
        let _scope = Profiler::use_filler(ongoing.filler());
    }
    assert_eq!(ongoing.results().times("root")[0].count, 2);
    ongoing.disable();
    assert!(ongoing.filler().is_inactive());

    let temp = tempfile::tempdir().unwrap();
    let mut single = SingleTickProfiler::in_directory(clock, temp.path().to_owned(), 10_000_000);
    {
        let _scope = Profiler::use_filler(single.start_tick());
        nanos.store(9_000_000, Relaxed);
    }
    assert!(single.end_tick().unwrap().is_none());
    {
        let _scope = Profiler::use_filler(single.start_tick());
        nanos.store(19_000_000, Relaxed);
    }
    let report = single.end_tick().unwrap().unwrap();
    assert!(
        fs::read_to_string(report)
            .unwrap()
            .contains("Time span: 10 ms\nTick span: 1 ticks")
    );
    assert!(single.end_tick().unwrap().is_none());
}

#[test]
fn guava_percentiles_interpolate_in_reverse_key_order() {
    assert_eq!(
        Percentiles::evaluate_i64(&[40, 10, 30, 20]),
        vec![(99, 39.7), (90, 37.0), (75, 32.5), (50, 25.0)]
    );
    assert!(Percentiles::evaluate(&[]).is_empty());
    assert!(
        Percentiles::evaluate(&[1.0, f64::NAN])
            .iter()
            .all(|(_, value)| value.is_nan())
    );
    assert!(
        Percentiles::evaluate(&[f64::NEG_INFINITY, f64::INFINITY])
            .iter()
            .all(|(_, value)| value.is_nan())
    );
}

#[test]
fn native_flight_recording_parses_and_serializes_canvas_fields() {
    let temp = tempfile::tempdir().unwrap();
    let (nanos, clock) = clock(SECOND);
    let profiler = JfrProfiler::new(temp.path(), clock);
    let path = temp.path().join("fixture.jfr.json");
    assert!(
        profiler
            .start_at(Environment::Server, path.clone())
            .unwrap()
    );
    assert!(!profiler.start(Environment::Server));

    let world = profiler.on_world_loaded_started().unwrap();
    let chunk = profiler
        .on_chunk_generate(ChunkGenerationEvent::new(
            (3, -9),
            "minecraft:the_nether",
            "full",
        ))
        .unwrap();
    let structure = profiler
        .on_structure_generate(StructureGenerationEvent {
            chunk_pos_x: -1,
            chunk_pos_z: 2,
            structure: "minecraft:fortress".into(),
            level: "minecraft:the_nether".into(),
            success: false,
        })
        .unwrap();
    profiler.on_client_tick(60);
    profiler.on_server_tick(12.5);
    let pending = profiler.on_world_loaded_started().unwrap();
    let packet = PacketEvent {
        protocol_id: "play".into(),
        packet_direction: "clientbound".into(),
        packet_id: "minecraft:foo".into(),
        remote_address: "localhost".into(),
        bytes: 22,
    };
    profiler.on_packet_sent(packet.clone());
    profiler.on_packet_sent(packet);
    profiler.on_region_file_read(ChunkRegionIoEvent::new(
        (-1, 32),
        "world",
        "minecraft:overworld",
        "chunk",
        2,
        55,
    ));

    let event = |start, end, event| RecordedEvent {
        start_nanos: start,
        end_nanos: end,
        event,
    };
    profiler.record(event(
        SECOND,
        SECOND,
        Event::CpuLoad(CpuLoadStat {
            jvm: 0.25,
            user_jvm: 0.5,
            system: 0.75,
        }),
    ));
    let heap = |timestamp, used, timing| {
        event(
            timestamp,
            timestamp,
            Event::GcHeap(GcHeapStat {
                timestamp_nanos: timestamp,
                heap_used: used,
                timing,
            }),
        )
    };
    profiler.record(heap(SECOND, 120, GcTiming::Before));
    profiler.record(heap(SECOND + 1, 50, GcTiming::After));
    nanos.store(3 * SECOND, Relaxed);
    profiler.record(heap(3 * SECOND, 150, GcTiming::Before));
    world.finish(true);
    chunk.finish(true);
    structure.finish(true);
    nanos.store(11 * SECOND, Relaxed);
    profiler.poll_periodic();
    assert_eq!(profiler.stop().unwrap(), path);
    assert!(!profiler.is_running());

    let raw: Recording = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(raw.events.iter().any(|event| matches!(&event.event,
        Event::NetworkSummary(summary) if summary.sent_packets == 2 && summary.sent_bytes == 44)));

    let stats = JfrStatsParser::parse(&path).unwrap();
    let json = stats.as_json();
    assert_eq!(
        fs::read_to_string(temp.path().join("jfr-report-fixture.json")).unwrap(),
        json
    );
    let result: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(result["startedEpoch"], 1000);
    assert_eq!(result["durationMs"], 10000);
    assert_eq!(result["worldGenDurationMs"], 2000);
    assert_eq!(result["serverTick"]["p99"].as_f64(), Some(12.5));
    assert_eq!(result["fps"]["minFps"], 60);
    assert_eq!(result["network"]["sent"]["totalBytes"], 44);
    assert_eq!(
        result["fileIO"]["chunksRead"]["topContributors"][0]["z"],
        32
    );
    assert_eq!(result["chunkGen"]["status"][0]["fastest"]["chunkPosZ"], 3);
    assert_eq!(
        result["chunkGen"]["status"][0]["fastest"]["worldPosZ"],
        -144
    );
    assert_eq!(result["structureGen"]["fastest"]["success"], true);
    assert!(result["structureGen"].get("secondSlowest").is_none());
    assert!(json.find("\"p99\"").unwrap() < json.find("\"p50\"").unwrap());

    assert!(
        profiler
            .start_at(Environment::Server, temp.path().join("new.jfr.json"))
            .unwrap()
    );
    pending.finish(true);
    let new = JfrStatsParser::parse(&profiler.stop().unwrap()).unwrap();
    assert!(new.world_creation_duration_nanos.is_none());
    assert!(new.as_json().contains("\"min\": Infinity"));
    assert!(!new.as_json().contains("\"fps\""));
}

struct Provider {
    initial: Option<Vec<MetricSampler>>,
}

impl MetricsSamplerProvider for Provider {
    fn samplers(&mut self, _: &CollectorSource) -> Vec<MetricSampler> {
        self.initial.take().unwrap_or_default()
    }
}

#[test]
fn metrics_recorder_samples_phases_and_records_threefold_tick_deviation() {
    let (nanos, clock) = clock(0);
    let temp = tempfile::tempdir().unwrap();
    let outcome = Arc::new(Mutex::new(None));
    let saved = outcome.clone();
    let profiled = Arc::new(AtomicI32::new(0));
    let tick_count = profiled.clone();
    let provider = Provider {
        initial: Some(vec![
            ServerMetricsSamplersProvider::tick_time_sampler(clock.clone()),
            MetricSampler::create_extract_sampler("extract", MetricCategory::EventLoops, || 42.0),
        ]),
    };
    let mut recorder = ActiveMetricsRecorder::create_started(
        provider,
        clock,
        Box::new(|work| work()),
        MetricsPersister::with_results_directory("server", temp.path()),
        Box::new(move |profile| tick_count.store(profile.tick_duration(), Relaxed)),
        Box::new(move |result| *saved.lock().unwrap() = Some(result.unwrap())),
    );

    for elapsed in [10, 29, 87] {
        recorder.start_tick();
        {
            let _scope = Profiler::use_filler(recorder.profiler());
            recorder.sample_during_extract();
            nanos.fetch_add(elapsed, Relaxed);
        }
        recorder.end_tick();
    }
    assert_eq!(recorder.deviations().values().next().unwrap()[0].tick, 3);
    recorder.end();
    recorder.start_tick();
    {
        let _scope = Profiler::use_filler(recorder.profiler());
        nanos.fetch_add(1, Relaxed);
    }
    recorder.end_tick();

    assert!(!recorder.is_recording());
    assert_eq!(profiled.load(Relaxed), 4);
    let saved = outcome.lock().unwrap().take().unwrap();
    assert_eq!(
        fs::read_to_string(saved.join("server/metrics/ticking.csv")).unwrap(),
        "@tick,ticktime\r\n1,10.0\r\n2,29.0\r\n3,87.0\r\n4,1.0\r\n"
    );
    assert_eq!(
        fs::read_to_string(saved.join("server/metrics/event-loops.csv")).unwrap(),
        "@tick,extract\r\n1,42.0\r\n2,42.0\r\n3,42.0\r\n"
    );
    assert_eq!(
        fs::read_dir(saved.join("server/deviations/ticktime"))
            .unwrap()
            .count(),
        1
    );
    fs::remove_dir_all(saved).unwrap();
}

#[test]
fn persister_writes_csv_deviations_and_zip() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("report");
    let mut sampler = MetricSampler::create("A,\"B", MetricCategory::ChunkRendering, || 7.0);
    sampler.on_end_tick(2);
    sampler.on_end_tick(4);
    let profile = FilledProfileResults::new(BTreeMap::new(), 0, 1, SECOND, 2);
    let deviations = Deviations::from([(
        sampler.id().clone(),
        vec![RecordedDeviation {
            timestamp: UNIX_EPOCH + Duration::from_millis(123),
            tick: 4,
            profiler_result_at_tick: Box::new(profile.clone()),
        }],
    )]);
    let persister = MetricsPersister::new("server");
    persister
        .save_reports_in(&directory, &mut [sampler], &deviations, &profile)
        .unwrap();
    let metrics = "server/metrics/chunk_rendering.csv";
    let csv = "@tick,\"A,\"\"B\"\r\n2,7.0\r\n3,0.0\r\n4,7.0\r\n";
    assert_eq!(fs::read_to_string(directory.join(metrics)).unwrap(), csv);
    assert!(
        directory
            .join("server/deviations/a__b/4@1970-01-01_00.00.00.123.txt")
            .exists()
    );

    let zip = temp.path().join("report.zip");
    MetricsPersister::archive_zip(&directory, &zip).unwrap();
    let bytes = fs::read(zip).unwrap();
    let mut offset = 0;
    let mut entries = Vec::new();
    while bytes[offset..].starts_with(b"PK\x03\x04") {
        use std::io::Read;
        let compressed =
            u32::from_le_bytes(bytes[offset + 18..offset + 22].try_into().unwrap()) as usize;
        let name_len =
            u16::from_le_bytes(bytes[offset + 26..offset + 28].try_into().unwrap()) as usize;
        let name = std::str::from_utf8(&bytes[offset + 30..offset + 30 + name_len]).unwrap();
        offset += 30 + name_len;
        let mut data = String::new();
        flate2::read::DeflateDecoder::new(&bytes[offset..offset + compressed])
            .read_to_string(&mut data)
            .unwrap();
        entries.push((name, data));
        offset += compressed;
    }
    assert!(bytes[offset..].starts_with(b"PK\x01\x02"));
    assert!(bytes[bytes.len() - 22..].starts_with(b"PK\x05\x06"));
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries.iter().find(|(name, _)| *name == metrics).unwrap().1,
        csv
    );
}

#[test]
fn recorder_expires_after_deadline_and_cancellation_emits_empty_profile() {
    let (nanos, clock) = clock(0);
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let temp = tempfile::tempdir().unwrap();
    let make_recorder = || {
        let outcomes = outcomes.clone();
        ActiveMetricsRecorder::create_started(
            ServerMetricsSamplersProvider::new(clock.clone(), false),
            clock.clone(),
            Box::new(|work| work()),
            MetricsPersister::with_results_directory("server", temp.path()),
            Box::new(move |profile| outcomes.lock().unwrap().push(profile.is_empty())),
            Box::new(|result| fs::remove_dir_all(result.unwrap()).unwrap()),
        )
    };

    let mut recorder = make_recorder();
    recorder.start_tick();
    nanos.store(10 * SECOND, Relaxed);
    recorder.end_tick();
    assert!(recorder.is_recording());
    recorder.start_tick();
    nanos.store(10 * SECOND + 1, Relaxed);
    recorder.end_tick();
    assert!(!recorder.is_recording());

    let mut recorder = make_recorder();
    recorder.cancel();
    assert!(!recorder.is_recording());
    assert_eq!(*outcomes.lock().unwrap(), [false, true]);
}
