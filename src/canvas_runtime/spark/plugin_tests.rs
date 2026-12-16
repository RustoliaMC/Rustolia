use super::*;
use std::collections::HashSet;
use std::sync::atomic::AtomicUsize;

#[test]
fn chunk_region_center_matches_java_record_and_chunk_middle() {
    let center = ChunkRegionCenter::from_chunk(0x1_0000_0003, -1, 2);
    assert_eq!(
        center.to_string(),
        "ChunkRegionCenter[id=4294967299, centerBlockX=-8, centerBlockZ=40]"
    );
    assert_eq!(center.hash_code(), 1714);
    assert_eq!(ChunkRegionCenter::UNKNOWN.hash_code(), 0);
    assert_eq!(
        ChunkRegionCenter::from_chunk(0, i32::MAX, i32::MIN),
        ChunkRegionCenter {
            id: 0,
            center_block_x: -8,
            center_block_z: 8,
        }
    );

    for different in [
        ChunkRegionCenter { id: 3, ..center },
        ChunkRegionCenter {
            center_block_x: 8,
            ..center
        },
        ChunkRegionCenter {
            center_block_z: 8,
            ..center
        },
    ] {
        assert_ne!(center, different);
        assert_eq!(HashSet::from([center, center, different]).len(), 2);
    }
    assert_eq!(
        ChunkRegionCenter::UNKNOWN.to_string(),
        "ChunkRegionCenter[id=-1, centerBlockX=0, centerBlockZ=0]"
    );
}

#[test]
fn abstract_chunk_info_compares_by_coordinates_and_keeps_region_id() {
    let unknown = AbstractFoliaChunkInfo::new(-3, 4, ChunkRegionCenter::UNKNOWN);
    let known = AbstractFoliaChunkInfo::new(-3, 4, ChunkRegionCenter::from_chunk(44, 5, 6));
    assert_eq!((known.get_x(), known.get_z()), (-3, 4));
    assert_eq!(
        (unknown.folia_region_id(), known.folia_region_id()),
        (-1, 44)
    );
    assert_eq!(unknown, known);
    assert_ne!(
        known,
        AbstractFoliaChunkInfo::new(4, -3, ChunkRegionCenter::UNKNOWN)
    );
    assert_eq!(HashSet::from([known, unknown]).len(), 1);
    assert_eq!(known.hash_code(), -7);
    assert_eq!(
        known.java_to_string(
            "io.canvasmc.canvas.spark.provider.FoliaWorldInfoProvider$FoliaChunkInfo"
        ),
        "io.canvasmc.canvas.spark.provider.FoliaWorldInfoProvider$FoliaChunkInfo@fffffff9"
    );
}

#[derive(Default)]
struct Profiling {
    active: bool,
    inspections: AtomicUsize,
}

impl SchedulerCallbacks for Profiling {
    fn is_region_profiling(&self) -> bool {
        self.active
    }

    fn is_profiling_thread(&self, id: u64, name: &str) -> bool {
        self.inspections.fetch_add(1, Ordering::Relaxed);
        (id, name) == (8, "profiled")
    }
}

#[test]
fn folia_tick_hook_filters_dispatch_and_increments_after_callbacks() {
    let hook = Arc::new(FoliaTickHook::default());
    let inactive = Profiling::default();
    let active = Profiling {
        active: true,
        ..Profiling::default()
    };
    let history = Arc::new(Mutex::new(Vec::new()));
    let first: TickCallback<i32> = {
        let history = history.clone();
        let hook = Arc::downgrade(&hook);
        Arc::new(move |tick| {
            assert_eq!(hook.upgrade().unwrap().current_tick(), tick);
            lock(&history).push((1, tick));
        })
    };
    let second: TickCallback<i32> = {
        let history = history.clone();
        Arc::new(move |tick| lock(&history).push((2, tick)))
    };
    hook.add_callback(first.clone());
    hook.add_callback(first.clone());
    hook.add_callback(second.clone());
    hook.on_tick(&inactive, 8, "profiled");
    assert_eq!(inactive.inspections.load(Ordering::Relaxed), 0);
    hook.on_tick(&active, 9, "profiled");
    hook.on_tick(&active, 8, "other");
    assert_eq!(hook.current_tick(), 0);

    hook.on_tick(&active, 8, "profiled");
    hook.start();
    hook.start();
    hook.remove_callback(&first);
    hook.close();
    hook.close();
    hook.on_tick(&active, 8, "profiled");
    assert_eq!(*lock(&history), [(1, 0), (2, 0), (2, 1)]);
    hook.remove_callback(&second);
    hook.remove_callback(&second);
    hook.on_tick(&active, 8, "profiled");
    assert_eq!(hook.current_tick(), 3);
    hook.tick.store(i32::MAX, Ordering::Relaxed);
    hook.on_tick(&active, 8, "profiled");
    assert_eq!(hook.current_tick(), i32::MIN);
}

#[test]
fn folia_tick_reporter_dispatches_milliseconds_with_a_callback_snapshot() {
    let reporter = Arc::new(FoliaTickReporter::default());
    let inactive = Profiling::default();
    let active = Profiling {
        active: true,
        ..Profiling::default()
    };
    let history = Arc::new(Mutex::new(Vec::new()));
    let second: TickCallback<f64> = {
        let history = history.clone();
        Arc::new(move |ms| lock(&history).push((2, ms)))
    };
    let first: TickCallback<f64> = {
        let history = history.clone();
        let reporter = Arc::downgrade(&reporter);
        let second = second.clone();
        Arc::new(move |ms| {
            lock(&history).push((1, ms));
            reporter.upgrade().unwrap().remove_callback(&second);
        })
    };
    reporter.add_callback(first.clone());
    reporter.add_callback(first.clone());
    reporter.add_callback(second.clone());
    reporter.on_tick(&inactive, 8, "profiled", 22.0);
    assert_eq!(inactive.inspections.load(Ordering::Relaxed), 0);
    reporter.on_tick(&active, 8, "other", 22.0);

    reporter.start();
    reporter.on_tick_nanos(&active, 8, "profiled", 1_234_567);
    reporter.close();
    reporter.on_tick(&active, 8, "profiled", 3.5);
    reporter.remove_callback(&first);
    reporter.on_tick_nanos(&active, 8, "profiled", 0);
    assert_eq!(*lock(&history), [(1, 1.234567), (2, 1.234567), (1, 3.5)]);
}

#[test]
fn folia_tick_statistics_select_the_canvas_windows_and_average_handles() {
    let mut windows = Vec::new();
    let region = FoliaTickStatistics::for_handle(19.5, |window| {
        let seconds = window.history_seconds();
        windows.push(seconds);
        Some(f64::from(seconds))
    });
    assert_eq!(windows, [5, 15, 60, 300, 900]);
    assert_eq!(
        [
            region.tps5_sec(),
            region.tps10_sec(),
            region.tps1_min(),
            region.tps5_min(),
            region.tps15_min()
        ],
        [5.0, 15.0, 60.0, 300.0, 900.0]
    );
    let empty = FoliaTickStatistics::for_handle(19.5, |_| None);
    let server = FoliaTickStatistics::for_server(19.5, |_| Some(8.5), [region, empty]);
    assert_eq!(server.game_target_tps(), 20);
    assert_eq!(server.tps5_sec(), 11.0);
    assert_eq!(server.tps10_sec(), 43.0 / 3.0);
    assert_eq!(server.tps15_min(), 928.0 / 3.0);
    assert_eq!(
        FoliaTickStatistics::for_server(19.5, |_| None, []).tps5_sec(),
        19.5
    );
    assert_eq!(
        FoliaTickStatistics::for_server(19.5, |_| Some(17.0), []).tps5_sec(),
        17.0
    );
    assert_eq!(
        FoliaTickStatistics::for_server(19.5, |_| Some(f64::INFINITY), [empty]).tps5_sec(),
        f64::INFINITY
    );
}

#[test]
fn folia_tick_statistics_duration_windows_are_empty() {
    let stats = FoliaTickStatistics::for_handle(20.0, |_| Some(4.0));
    assert!(!stats.is_duration_supported());
    for duration in [
        stats.duration10_sec(),
        stats.duration1_min(),
        stats.duration5_min(),
    ] {
        for value in [
            duration.mean(),
            duration.min(),
            duration.max(),
            duration.median(),
            duration.percentile95th(),
        ] {
            assert_eq!(value.to_bits(), 0);
        }
        for fraction in [
            f64::NEG_INFINITY,
            -1.0,
            0.0,
            0.5,
            0.95,
            1.0,
            2.0,
            f64::INFINITY,
            f64::NAN,
        ] {
            assert_eq!(duration.percentile(fraction).to_bits(), 0);
        }
    }
}

#[test]
fn spark_profiler_queries_live_region_and_global_handle_scopes() {
    use crate::region::ChunkPos;
    use crate::scheduler::Scheduler;
    use crate::scheduler::profiler::{RegionProfiler, SparkTickScope};
    use crate::tick::TickRate;
    use std::num::NonZeroUsize;

    let mut scheduler = Scheduler::new(4, TickRate::default());
    let id = scheduler.load(ChunkPos::new(0, 0)).unwrap();
    let profiler = RegionProfiler::default();
    scheduler.run_ticks_with(1, NonZeroUsize::MIN, |tick, world| {
        assert_eq!(tick.region, id);
        let region = profiler.tick_statistics(world, SparkTickScope::Region(id), |_| {
            panic!("region scope queried the global handle")
        });
        assert_eq!(region.tps5_sec(), 20.0);
        let global = profiler.tick_statistics(world, SparkTickScope::GlobalTick, |_| Some(8.0));
        assert_eq!(global.tps5_sec(), 8.0);
        let server = profiler.tick_statistics(world, SparkTickScope::Server, |_| Some(8.0));
        assert_eq!(server.tps5_sec(), 14.0);
    });
}
