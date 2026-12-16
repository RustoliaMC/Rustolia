#![forbid(unsafe_code)]

use rustolia::canvas_runtime::threadedregions::{SchedulerBackend, SchedulerKind, SchedulerSetup};
use rustolia::canvas_vendor_api::{
    api::{WorldUnloadHandlers, WorldUnloadResult},
    simd::MAP_COLORS,
};
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::{ChunkAntiXray, ChunkIds, Lighting, encode_chunk_with};
use rustolia::config::{CanvasConfig, WorldUnloadState};
use rustolia::level::BuiltinDimension;
use rustolia::moonrise_paper::{
    ChunkPos as MoonrisePos,
    region::{Priority, QueueKind},
};
use rustolia::paper_config_runtime::{
    Node, configuration::WorldContext, mapping::ConfigurationPart,
};
use rustolia::paper_server_runtime::antixray::{BitStorageReader, BlockKind, StatePhysics};
use rustolia::properties::ServerProperties;
use rustolia::region::ChunkPos;
use rustolia::server_services::watchdog::{WatchdogHost, WatchdogThreadInfo};
use rustolia::util_core::time;
use std::{
    fs, io,
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

fn world(directory: &Path, dimension: BuiltinDimension) -> WorldContext {
    WorldContext {
        directory: directory.to_owned(),
        key: dimension.id().parse().unwrap(),
        spigot: Default::default(),
    }
}

#[test]
fn unified_loading_preserves_every_source_and_validates_each_dimension() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config");
    let dimension = root.path().join("nether");
    fs::create_dir(&config).unwrap();
    fs::create_dir(&dimension).unwrap();
    let sources = [
        (
            "config/canvas-server.yml",
            "\u{feff}# Canvas server\r\nlogs: {strip-ansi: true}\r\nfuture: [1, 2]\r\n",
        ),
        (
            "config/canvas-worlds.yml",
            "# Canvas worlds\nentities: {fast-orbs: true}\nfuture-world: [true]\n",
        ),
        (
            "config/paper-global.yml",
            "# Paper server\n_version: 30\nthreaded-regions: {scheduler: EDF, threads: 2, grid-exponent: 3}\nplugin-extension: {mode: 'keep'}\n",
        ),
        (
            "config/paper-world-defaults.yml",
            "# Paper defaults\n_version: 31\nanticheat: {anti-xray: {enabled: true, engine-mode: 3}}\nunknown-default: 4\n",
        ),
        (
            "nether/canvas-patch.yml",
            "# Canvas patch\nentities: {fast-orbs: false}\nunknown-patch: yes\n",
        ),
        (
            "nether/paper-world.yml",
            "# Paper override\nanticheat: {anti-xray: {max-block-height: 32}}\nunknown-paper-world: 9\n",
        ),
    ];
    for (path, source) in sources {
        fs::write(root.path().join(path), source).unwrap();
    }
    let loaded = CanvasConfig::load(root.path()).unwrap();
    assert!(loaded.worlds.entities.fast_orbs);
    assert!(loaded.console_strip_ansi);
    let context = world(&dimension, BuiltinDimension::Nether);
    let nether = loaded.resolve_dimension(&context).unwrap();
    let end = loaded
        .resolve_dimension(&world(&root.path().join("end"), BuiltinDimension::End))
        .unwrap();
    assert!(!nether.canvas.entities.fast_orbs);
    assert!(end.canvas.entities.fast_orbs);
    assert_eq!(
        nether.paper.loaded.configuration.world_key(),
        "minecraft:the_nether"
    );
    assert_eq!(nether.anti_xray.max_block_height, 32);
    assert_eq!(end.anti_xray.max_block_height, 64);
    assert!(nether.anti_xray.enabled);
    assert_eq!(nether.anti_xray.mode as u8, 3);
    assert_eq!(loaded.paper.global.loaded.migration.applied, [31]);
    assert_eq!(loaded.paper.global.loaded.configuration.version(), 31);
    assert_eq!(
        loaded
            .paper
            .global
            .loaded
            .document
            .get(&["plugin-extension", "mode"]),
        Some(&Node::from("keep"))
    );
    assert_eq!(
        end.paper.loaded.configuration.setting(&["unknown-default"]),
        None
    );
    for ((path, expected), actual) in sources.into_iter().zip([
        loaded.server.original_yaml(),
        loaded.worlds.original_yaml(),
        loaded.paper.global.original_yaml(),
        loaded.paper.world_defaults.original_yaml(),
        nether.canvas.original_yaml(),
        nether.paper.original_yaml(),
    ]) {
        assert_eq!(actual, expected);
        let path = root.path().join(path);
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        fs::write(path, actual).unwrap();
    }
    let round_trip = CanvasConfig::load(root.path()).unwrap();
    assert_eq!(
        round_trip.resolve_dimension(&context).unwrap().anti_xray,
        nether.anti_xray
    );

    for invalid in [
        "_version: 32",
        "_version: '31'",
        "anticheat: {anti-xray: {engine-mode: 4}}",
    ] {
        fs::write(dimension.join("paper-world.yml"), invalid).unwrap();
        assert_eq!(
            loaded.resolve_dimension(&context).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    fs::write(dimension.join("canvas-patch.yml"), "entities: false").unwrap();
    assert!(loaded.for_dimension(&dimension).is_err());
    fs::write(config.join("paper-global.yml"), "_version: -1").unwrap();
    assert!(
        CanvasConfig::load(root.path())
            .unwrap_err()
            .to_string()
            .contains("paper-global.yml")
    );
}

#[derive(Default)]
struct Ids<'a>(Option<ChunkAntiXray<'a>>);

const BLOCKS: [&str; 8] = [
    "minecraft:air",
    "minecraft:stone",
    "minecraft:diamond_ore",
    "minecraft:gold_ore",
    "minecraft:deepslate",
    "minecraft:netherrack",
    "minecraft:end_stone",
    "minecraft:water",
];

fn id(name: &str) -> Option<u32> {
    BLOCKS
        .iter()
        .position(|entry| *entry == name)
        .map(|index| index as u32)
        .or_else(|| name.strip_prefix("test:")?.parse().ok())
}

impl ChunkIds for Ids<'_> {
    fn anti_xray(&self, _: &ChunkData) -> Option<ChunkAntiXray<'_>> {
        let context = self.0.as_ref()?;
        Some(ChunkAntiXray { ..*context })
    }
    fn block_id(&self, state: &BlockState) -> Option<u32> {
        id(&state.name().to_string_lossy())
    }
    fn biome_id(&self, name: &str) -> Option<u32> {
        (name == "minecraft:plains").then_some(7)
    }
    fn block_bits(&self) -> u8 {
        15
    }
    fn biome_bits(&self) -> u8 {
        7
    }
}

fn flat(x: i32) -> ChunkData {
    ChunkData::new_flat(
        ChunkPos::new(x, 0),
        0,
        2,
        &[(32, BlockState::new("minecraft:stone"))],
        "minecraft:plains",
    )
    .unwrap()
}

fn varint(input: &mut &[u8]) -> usize {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let (&byte, rest) = input.split_first().unwrap();
        *input = rest;
        value |= usize::from(byte & 127) << shift;
        if byte < 128 {
            return value;
        }
    }
    panic!("invalid test VarInt")
}

fn unpack(data: &[u8]) -> [u32; 4096] {
    let mut input = &data[5..];
    let bits = data[4];
    if bits == 0 {
        return [varint(&mut input) as u32; 4096];
    }
    let palette = if bits <= 8 {
        let count = varint(&mut input);
        (0..count).map(|_| varint(&mut input) as u32).collect()
    } else {
        Vec::new()
    };
    let mut reader = BitStorageReader::new(input, bits, 0).unwrap();
    std::array::from_fn(|_| {
        let slot = reader.read().unwrap();
        if palette.is_empty() {
            slot
        } else {
            palette[slot as usize]
        }
    })
}

fn packet_parts(mut packet: &[u8]) -> (&[u8], &[u8], &[u8]) {
    let all = packet;
    packet = &packet[8..];
    let maps = varint(&mut packet);
    for _ in 0..maps {
        varint(&mut packet);
        let size = varint(&mut packet);
        packet = &packet[size * 8..];
    }
    let header = &all[..all.len() - packet.len()];
    let length = varint(&mut packet);
    let (sections, rest) = packet.split_at(length);
    (header, sections, rest)
}

fn cell(x: usize, y: usize, z: usize) -> usize {
    (y * 16 + z) * 16 + x
}

fn controller(
    root: &Path,
    mode: u8,
) -> rustolia::paper_server_runtime::antixray::ChunkPacketBlockControllerAntiXray {
    let dir = root.join("config");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("paper-world-defaults.yml"), format!(
        "anticheat:\n  anti-xray:\n    enabled: true\n    use-permission: true\n    engine-mode: {mode}\n    hidden-blocks: [diamond_ore, gold_ore]\n    replacement-blocks: [stone]\n    max-block-height: 16\n"
    )).unwrap();
    let settings = CanvasConfig::load(root)
        .unwrap()
        .resolve_dimension(&world(root, BuiltinDimension::Overworld))
        .unwrap()
        .anti_xray;
    let ids = [0, 1, 2, 3, 4, 5, 6, 7];
    settings
        .controller(
            |name| {
                let default = id(name).unwrap();
                Ok(BlockKind {
                    default,
                    states: &ids[default as usize..=default as usize],
                    air: default == 0,
                    entity_block: false,
                })
            },
            ids.into_iter().map(|id| StatePhysics {
                id,
                redstone_conductor: (1..=6).contains(&id),
                excluded_conductor: false,
                stationary_lava: false,
            }),
        )
        .unwrap()
        .unwrap()
}

#[test]
fn all_modes_obfuscate_encoded_sections_using_neighbors_and_original_height() {
    let root = tempfile::tempdir().unwrap();
    let mut chunk = flat(0);
    for (x, y, z) in [(0, 8, 8), (8, 8, 8), (6, 6, 7), (8, 18, 8)] {
        chunk
            .set_block(x, y, z, BlockState::new("minecraft:diamond_ore"))
            .unwrap();
    }
    chunk
        .set_block(6, 6, 6, BlockState::new("minecraft:air"))
        .unwrap();
    let west = flat(-1);
    let encode = |ids: &Ids<'_>| encode_chunk_with(&chunk, ids, 2, Lighting::Stored).unwrap();
    let baseline = encode(&Ids::default());
    for mode in 1..=3 {
        let controller = controller(root.path(), mode);
        let context = ChunkAntiXray {
            controller: &controller,
            dimension: BuiltinDimension::Overworld,
            neighbors: [Some(&west), None, None, None],
            bypass_permission: false,
            seed: NonZeroU32::new(21).unwrap(),
        };
        let encoded = encode(&Ids(Some(ChunkAntiXray { ..context })));
        assert_eq!(
            encode(&Ids(Some(ChunkAntiXray {
                bypass_permission: true,
                ..context
            }))),
            baseline
        );
        let (header, sections, trailer) = packet_parts(&encoded);
        let (base_header, base_sections, base_trailer) = packet_parts(&baseline);
        assert_eq!(header, base_header);
        assert_eq!(trailer, base_trailer);
        // The second section and the first section's biome palette retain
        // the exact wire representation they had before obfuscation.
        let unchanged_tail = 2 + 4 + 1 + 1 + 2 + 256 * 8 + 2;
        assert_eq!(
            sections[sections.len() - unchanged_tail..],
            base_sections[base_sections.len() - unchanged_tail..]
        );
        assert_eq!(&sections[..4], &base_sections[..4]);
        let states = unpack(sections);
        assert_eq!(states[cell(6, 6, 7)], 2);
        assert_eq!(states[cell(6, 6, 6)], 0);
        let row: Vec<_> = (1..15).map(|x| states[cell(x, 8, 8)]).collect();
        match mode {
            1 => {
                assert_eq!(states[cell(0, 8, 8)], 1);
                assert_eq!(row, [1; 14]);
                let no_neighbors = encode(&Ids(Some(ChunkAntiXray {
                    neighbors: [None; 4],
                    ..context
                })));
                assert_eq!(unpack(packet_parts(&no_neighbors).1)[cell(0, 8, 8)], 2);
            }
            2 => {
                assert!(row.iter().all(|&id| matches!(id, 2 | 3)));
                assert!(row.contains(&2) && row.contains(&3));
            }
            3 => {
                assert!(matches!(row[0], 2 | 3));
                assert_eq!(row, [row[0]; 14]);
                assert!((1..15).any(|y| states[cell(8, y, 8)] != row[0]));
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(
        *chunk.block(8, 8, 8).unwrap().name(),
        "minecraft:diamond_ore"
    );
}

#[test]
fn reserves_uniform_palettes_and_promotes_local_palettes_to_direct_ids() {
    let root = tempfile::tempdir().unwrap();
    let controller = controller(root.path(), 2);
    let ids = Ids(Some(ChunkAntiXray {
        controller: &controller,
        dimension: BuiltinDimension::Overworld,
        neighbors: [None; 4],
        bypass_permission: false,
        seed: NonZeroU32::MIN,
    }));
    for (distinct, bits) in [(0, 4), (15, 5), (255, 15), (256, 15)] {
        let mut chunk = flat(0);
        for index in 0..distinct {
            chunk
                .set_block(
                    index % 16,
                    0,
                    index / 16,
                    BlockState::new(format!("test:{}", index + 256)),
                )
                .unwrap();
        }
        let packet = encode_chunk_with(&chunk, &ids, 2, Lighting::Stored).unwrap();
        let (_, sections, _) = packet_parts(&packet);
        assert_eq!(sections[4], bits);
        let states = unpack(sections);
        assert!(matches!(states[cell(8, 8, 8)], 2 | 3));
        for index in 0..distinct {
            assert_eq!(states[index as usize], index as u32 + 256);
        }
    }
}

#[derive(Default)]
struct Scheduler {
    started: bool,
    threads: usize,
}

impl SchedulerBackend for Scheduler {
    fn core_thread_count(&self) -> usize {
        self.threads
    }
    fn start(&mut self) -> io::Result<()> {
        self.started = true;
        Ok(())
    }
    fn set_thread_allocation(&mut self, _: &[usize], _: Duration, _: Duration) -> io::Result<bool> {
        panic!("EDF must use its configured thread count")
    }
}

struct Host(PathBuf, std::sync::mpsc::Sender<()>);

impl WatchdogHost for Host {
    fn is_running(&self) -> bool {
        self.1.send(()).unwrap();
        false
    }
    fn next_tick_time(&self) -> Instant {
        unreachable!()
    }
    fn milliseconds_per_tick(&self) -> f32 {
        unreachable!()
    }
    fn server_directory(&self) -> &Path {
        &self.0
    }
    fn running_thread(&self) -> thread::ThreadId {
        thread::current().id()
    }
    fn system_report(&self) -> String {
        unreachable!()
    }
    fn random_tick_speed(&self) -> String {
        unreachable!()
    }
    fn level_stats(&self) -> Vec<(String, String)> {
        unreachable!()
    }
    fn thread_info(&self) -> Vec<WatchdogThreadInfo> {
        unreachable!()
    }
    fn log(&self, _: &str) {
        unreachable!()
    }
    fn shutdown(&self, _: i32, _: Duration) {
        unreachable!()
    }
}

#[test]
fn operations_use_configured_scheduler_pools_watchdog_and_console_formatter() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("config");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("paper-global.yml"),
        "chunk-system: {worker-threads: 2, io-threads: 1}\nthreaded-regions: {threads: 3, grid-exponent: 3, scheduler: EDF}\nwatchdog: {early-warning-delay: 20, early-warning-every: 10}\n").unwrap();
    fs::write(dir.join("canvas-server.yml"), "logs: {strip-ansi: true}\n").unwrap();
    let config = CanvasConfig::load(root.path()).unwrap();
    let moonrise = config.moonrise();
    let mut scheduler = moonrise
        .region_scheduler(NonZeroUsize::MIN, None, false, |setup| {
            assert_eq!(setup, SchedulerSetup::Edf { threads: 3 });
            Ok(Scheduler {
                threads: 3,
                ..Default::default()
            })
        })
        .unwrap();
    scheduler.start(3).unwrap();
    assert_eq!(scheduler.entry(), SchedulerKind::Edf);
    assert!(scheduler.scheduler().started);
    let pools = moonrise.chunk_pools(8).unwrap();
    assert_eq!(pools.worker.core_threads().len(), 2);
    assert_eq!(pools.io.core_threads().len(), 1);
    let tasks = moonrise.region_tasks();
    let pos = MoonrisePos::new(15, 0);
    tasks.bind_section(1, MoonrisePos::new(8, 0), 2);
    assert_eq!(tasks.section_lower_left(pos), MoonrisePos::new(8, 0));
    let order = Arc::new(Mutex::new(Vec::new()));
    for (priority, marker) in [(Priority::Normal, 1), (Priority::Highest, 2)] {
        let order = Arc::clone(&order);
        tasks
            .queue(1, pos, QueueKind::Chunk, priority, move || {
                order.lock().unwrap().push(marker)
            })
            .unwrap();
    }
    let region = tasks.owner(1, pos).unwrap();
    assert!(tasks.execute_chunk(region));
    assert!(tasks.execute_chunk(region));
    assert_eq!(*order.lock().unwrap(), [2, 1]);

    let properties = ServerProperties::from_bytes(b"max-tick-time=60\n").unwrap();
    let watchdog = config.watchdog(&properties);
    assert_eq!(watchdog.max_tick_time, Some(Duration::from_millis(60)));
    assert_eq!(
        watchdog.warning_due_at(time::constant(19_000_000), 0, None),
        None
    );
    assert_eq!(
        watchdog.warning_due_at(time::constant(20_000_000), 0, None),
        Some(20_000_000)
    );
    assert_eq!(
        watchdog.warning_due_at(time::constant(29_000_000), 0, Some(20_000_000)),
        None
    );
    let (signal, started) = std::sync::mpsc::channel();
    let host = Arc::new(Host(root.path().to_owned(), signal));
    let mut worker = watchdog.start(host.clone()).unwrap().unwrap();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.stop().unwrap();
    let off = properties
        .with_overrides([("max-tick-time", "-1")])
        .unwrap();
    assert!(config.watchdog(&off).start(host).unwrap().is_none());

    let mut out = "\u{1b}[32mprefix ".to_owned();
    config.format_console("\u{1b}[31;1mmessage\u{1b}[0m", &mut out);
    assert_eq!(out, "\u{1b}[32mprefix message");
    let mut out = String::new();
    CanvasConfig::default().format_console("\u{1b}[31mmessage", &mut out);
    assert_eq!(out, "\u{1b}[31mmessage");
}

#[test]
fn vendor_world_unload_dispatches_before_shutdown_and_palette_handles_alpha() {
    use WorldUnloadResult::*;
    let mut handlers = WorldUnloadHandlers::default();
    handlers.register(|event| {
        assert!(!event.is_asynchronous());
        event.set_cancelled(*event.world() == "cancelled");
    });
    let state = WorldUnloadState::default();
    assert_eq!(
        WorldUnloadState {
            players_joining: true,
            ..state
        }
        .unload("nether", &handlers, |_| panic!(
            "joining players block unload"
        )),
        FailPlayersJoining
    );
    assert_eq!(
        state.unload("cancelled", &handlers, |_| panic!("event cancelled")),
        FailUnloadEvent
    );
    assert!(
        state
            .unload("nether", &handlers, |world| {
                assert_eq!(world, "nether");
                Success
            })
            .is_success()
    );

    let config = CanvasConfig::default();
    let mut output = [0; 5];
    config
        .match_map_colors(
            &[
                MAP_COLORS[4] | 0xff00_0000,
                0x7fff_ffff,
                MAP_COLORS[5] | 0xff00_0000,
            ],
            &mut output,
            NonZeroUsize::new(2).unwrap(),
        )
        .unwrap();
    assert_eq!(output, [4, 0, 5, 0, 0]);
}

#[test]
fn live_watchdog_reports_running_ticks_recovery_and_shutdown() {
    use rustolia::moonrise_paper::runtime::FoliaWatchdogThread;
    use rustolia::scheduler::Scheduler;
    use std::sync::mpsc;

    let mut scheduler = Scheduler::default();
    let center = ChunkPos::new(-3, 8);
    let region = scheduler.load(center).unwrap();
    let (entered, running) = mpsc::channel();
    let (release_region, region_release) = mpsc::channel();
    let (release_global, global_release) = mpsc::channel();
    let region_gate = Mutex::new(Some(region_release));
    let global_gate = Mutex::new(Some(global_release));
    let entered_region = entered.clone();
    let (recovered, recovery) = mpsc::channel();
    let recovered = Mutex::new(Some(recovered));
    let timeout = Duration::from_secs(10);
    let executor = scheduler
        .start(
            NonZeroUsize::new(2).unwrap(),
            NonZeroUsize::new(32).unwrap(),
            move |_, _, _| {
                if let Some(release) = region_gate.lock().unwrap().take() {
                    entered_region
                        .send((Some(region), thread::current().id()))
                        .unwrap();
                    let _ = release.recv_timeout(timeout);
                } else if let Some(recovered) = recovered.lock().unwrap().take() {
                    let _ = recovered.send(());
                }
            },
            move |_, _| {
                if let Some(release) = global_gate.lock().unwrap().take() {
                    entered.send((None, thread::current().id())).unwrap();
                    let _ = release.recv_timeout(timeout);
                }
            },
        )
        .unwrap();
    let workers: std::collections::HashMap<_, _> = (0..2)
        .map(|_| running.recv_timeout(timeout).unwrap())
        .collect();
    let live = executor.handle();
    let now = Instant::now();
    assert!(live.poll_watchdog(now + Duration::from_secs(4)).is_empty());
    let first = now + Duration::from_secs(6);
    let alerts = live.poll_watchdog(first);
    assert_eq!(alerts.len(), 2);
    for alert in &alerts {
        let id = alert.tick.live_region.as_ref().map(|region| {
            assert_eq!(region.world.as_ref(), "overworld");
            assert_eq!(region.center, Some(center));
            region.id
        });
        assert_eq!(alert.tick.thread.id(), workers[&id]);
        assert!(
            alert
                .tick
                .thread
                .name()
                .unwrap()
                .starts_with("Folia Region Scheduler Thread #")
        );
        let elapsed = alert.elapsed.as_secs_f64();
        let expected = if id.is_some() {
            format!(
                "Tick region located in world 'overworld' around chunk '[-3, 8]' has not responded in {elapsed:.2}ss:"
            )
        } else {
            format!("Global region has not responded in {elapsed:.2}ss:")
        };
        assert_eq!(alert.message(), expected);
    }
    assert_eq!(
        FoliaWatchdogThread::BREAK_LINE,
        "----------------------------------------------------------"
    );
    let boundary = first + Duration::from_secs(5);
    assert!(live.poll_watchdog(boundary).is_empty());
    let repeat_at = boundary + Duration::from_nanos(1);
    let repeat = live.poll_watchdog(repeat_at);
    assert_eq!(repeat.len(), 2);
    assert!(repeat.iter().all(|alert| alert.elapsed.as_secs() >= 11));

    release_region.send(()).unwrap();
    recovery.recv_timeout(timeout).unwrap();
    let after_recovery = live.poll_watchdog(repeat_at + Duration::from_secs(6));
    assert_eq!(
        after_recovery
            .iter()
            .filter(|alert| alerts
                .iter()
                .any(|old| old.tick.started == alert.tick.started))
            .map(|alert| alert.tick.live_region.as_ref().map(|region| region.id))
            .collect::<Vec<_>>(),
        [None]
    );
    executor.request_stop();
    assert!(
        live.poll_watchdog(repeat_at + Duration::from_secs(30))
            .is_empty()
    );
    release_global.send(()).unwrap();
    executor.join().unwrap();
}

struct SaveMessages {
    events: std::sync::mpsc::Sender<Result<String, (String, io::ErrorKind)>>,
    begin: Option<std::sync::mpsc::Receiver<()>>,
}

impl rustolia::play::SaveAllSink for SaveMessages {
    fn message(&mut self, message: &str) {
        assert_eq!(thread::current().name(), Some("rustolia-save-all"));
        self.events.send(Ok(message.into())).unwrap();
        if message.starts_with("Saving ")
            && let Some(begin) = self.begin.take()
        {
            begin.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }

    fn failure(&mut self, message: &str, error: &io::Error) {
        self.events
            .send(Err((message.into(), error.kind())))
            .unwrap();
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn async_save_all_propagates_tickets_and_deduplicates_in_flight_saves() {
    let root = tempfile::tempdir().unwrap();
    let registry = Arc::new(
        rustolia::registry::RegistrySnapshot::load(rustolia::registry::VANILLA_SNAPSHOT).unwrap(),
    );
    let server = rustolia::play::LocalServer::start(root.path(), 0, registry).unwrap();
    let live = server.world_access().scheduler();
    let first = live.load(ChunkPos::new(0, 0)).unwrap();
    let second = live.load(ChunkPos::new(256, 0)).unwrap();
    assert_ne!(first, second);
    let retired = live.load(ChunkPos::new(512, 0)).unwrap();
    live.unload(ChunkPos::new(512, 0)).unwrap();
    let (events, messages) = std::sync::mpsc::channel();
    let (resume, begin) = std::sync::mpsc::channel();
    let save = server.save_all_async(
        true,
        false,
        SaveMessages {
            events,
            begin: Some(begin),
        },
    );
    let timeout = Duration::from_secs(10);
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saved global data".into())
    );
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saving 2 regions".into())
    );

    let provider = server.region_save_provider();
    for id in [first, second] {
        let tick = live.region_tick_number(id).unwrap();
        let deadline = Instant::now() + timeout;
        while live.region_tick_number(id).unwrap() <= tick {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(provider(BuiltinDimension::Overworld, id, false).is_none());
    }
    assert!(provider(BuiltinDimension::Overworld, retired, false).is_none());
    resume.send(()).unwrap();
    let saved = messages.recv_timeout(timeout).unwrap().unwrap();
    assert!(
        saved.starts_with("Saved 2 regions in ") && saved.ends_with('s'),
        "{saved}"
    );
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saved the game".into())
    );
    save.wait().unwrap();
    for id in [first, second] {
        assert!(provider(BuiltinDimension::Overworld, id, false).is_some());
    }
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn async_save_all_completes_with_no_regions() {
    let root = tempfile::tempdir().unwrap();
    let registry = Arc::new(
        rustolia::registry::RegistrySnapshot::load(rustolia::registry::VANILLA_SNAPSHOT).unwrap(),
    );
    let server = rustolia::play::LocalServer::start(root.path(), 0, registry).unwrap();
    assert!(server.world_access().scheduler().region_ids().is_empty());
    let (events, messages) = std::sync::mpsc::channel();
    let save = server.save_all_async(
        true,
        true,
        SaveMessages {
            events,
            begin: None,
        },
    );
    for line in ["Saved global data", "No regions to save", "Saved the game"] {
        assert_eq!(
            messages.recv_timeout(Duration::from_secs(10)).unwrap(),
            Ok(line.into())
        );
    }
    save.wait().unwrap();
    server.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn async_save_all_reports_each_region_error_and_can_retry() {
    let root = tempfile::tempdir().unwrap();
    let registry = Arc::new(
        rustolia::registry::RegistrySnapshot::load(rustolia::registry::VANILLA_SNAPSHOT).unwrap(),
    );
    let server = rustolia::play::LocalServer::start(root.path(), 0, registry).unwrap();
    let live = server.world_access().scheduler();
    live.load(ChunkPos::new(0, 0)).unwrap();
    live.load(ChunkPos::new(256, 0)).unwrap();
    let broken = root.path().join("rustolia.items.dat");
    fs::create_dir(&broken).unwrap();
    let (events, messages) = std::sync::mpsc::channel();
    let save = server.save_all_async(
        false,
        false,
        SaveMessages {
            events,
            begin: None,
        },
    );
    let timeout = Duration::from_secs(10);
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saved global data".into())
    );
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saving 2 regions".into())
    );
    for _ in 0..2 {
        assert_eq!(
            messages.recv_timeout(timeout).unwrap(),
            Err((
                "Could not save the game (is there enough space on the disk?)".into(),
                io::ErrorKind::InvalidInput
            )),
        );
    }
    assert_eq!(save.wait().unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        messages.recv_timeout(timeout),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    );

    fs::remove_dir(broken).unwrap();
    let (events, messages) = std::sync::mpsc::channel();
    let retry = server.save_all_async(
        false,
        false,
        SaveMessages {
            events,
            begin: None,
        },
    );
    for _ in 0..3 {
        messages.recv_timeout(timeout).unwrap().unwrap();
    }
    assert_eq!(
        messages.recv_timeout(timeout).unwrap(),
        Ok("Saved the game".into())
    );
    retry.wait().unwrap();
    server.shutdown().unwrap();
}
