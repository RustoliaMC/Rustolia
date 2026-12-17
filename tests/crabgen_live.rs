//! Live player and plugin requests into empty mounted Java saves.
//! Uses protocol 777, the local 26.3 snapshots and the CrabGen data directory
//! selected by `CRABGEN_DATA_263` (default `target/registry/crabgen-26.3`).
//! `CRABGEN_CAPTURE_263` optionally names a new directory for the solo player test.
//! The server listens only on loopback. No launcher, Java process or existing save is used.
//! The five-second region metrics are observations, not performance assertions.

use flate2::{Compression, write::GzEncoder};
use rustolia::{
    level::{ANVIL_VERSION, LevelMetadata},
    nbt::{Compound, Tag, write_file},
    play::{DedicatedWorld, LocalServer, PlaySettings},
    player_data::{PlayerData, PlayerPose, player_path},
    properties::ServerProperties,
    protocol::{Connection, Profile},
    queue::Priority,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    storage::{RegionFile, RegionPos},
    ticket::ENTITY_TICKING_LEVEL,
};
use std::{
    fs,
    io::{self, Write},
    net::TcpStream,
    path::Path,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const SEED: i64 = 12345;
const TARGET: ChunkPos = ChunkPos::new(1024, 1024);
const PLAYER: [f64; 3] = [16384.5, 272., 16384.5];
const EDIT: [i32; 3] = [16392, 280, 16392];
const GEM: &str = "minecraft:diamond_block";
const TIMEOUT: Duration = Duration::from_secs(120);
type Peer = Connection<TcpStream>;

#[path = "crabgen_live/departure.rs"]
mod departure;
#[path = "crabgen_live/edge.rs"]
mod edge;
#[path = "crabgen_live/overlap.rs"]
mod overlap;
#[path = "crabgen_live/parallel.rs"]
mod parallel;
#[path = "crabgen_live/retained.rs"]
mod retained;
#[path = "crabgen_live/running.rs"]
mod running;
#[path = "crabgen_live/square.rs"]
mod square;
#[path = "crabgen_live/trial.rs"]
mod trial;

#[derive(Clone, Copy)]
enum Arrival {
    Solo,
    Frozen,
    Bubbles,
    Edge,
    Trial,
    NeighborLeaves,
}

impl Arrival {
    fn center(self) -> ChunkPos {
        match self {
            Self::Bubbles => ChunkPos::new(1026, 1023),
            Self::Edge => edge::SOURCE,
            Self::Trial => ChunkPos::new(1022, 1029),
            _ => TARGET,
        }
    }

    fn spawn(self) -> [f64; 3] {
        let pos = self.center();
        // Start half a block from the seam we will cross and return over.
        let local_x = if matches!(self, Self::Edge) {
            15.5
        } else {
            0.5
        };
        [
            f64::from(pos.x * 16) + local_x,
            PLAYER[1],
            f64::from(pos.z * 16) + 0.5,
        ]
    }

    fn marker(self) -> [i32; 3] {
        let pos = self.center();
        [pos.x * 16 + 8, EDIT[1], pos.z * 16 + 8]
    }

    fn paused(self) -> bool {
        matches!(
            self,
            Self::Frozen | Self::Bubbles | Self::Edge | Self::Trial
        )
    }

    fn check(self, chunk: &rustolia::chunk::ChunkData) {
        match self {
            Self::Frozen => check_activation(chunk),
            Self::Bubbles => bubbles::verify(chunk),
            Self::Edge => edge::verify_source(chunk),
            Self::Trial => trial::verify(chunk),
            _ => {}
        }
    }
}

#[path = "crabgen_live/bubbles.rs"]
mod bubbles;

// Keep the world spawn far from the test, so it cannot warm up the target.
fn write_fixture(world: &Path) -> io::Result<Vec<u8>> {
    write_at(world, PLAYER)
}

fn write_at(world: &Path, spawn: [f64; 3]) -> io::Result<Vec<u8>> {
    write_configured(world, spawn, SEED, false)
}

fn write_configured(
    world: &Path,
    spawn: [f64; 3],
    seed: i64,
    structures: bool,
) -> io::Result<Vec<u8>> {
    fs::create_dir_all(world.join("players/data"))?;
    fs::create_dir(world.join("region"))?;
    let generation = [
        ("seed", Tag::Long(seed)),
        ("generate_features", Tag::Byte(i8::from(structures))),
    ];
    // Keep the seed-zero capture around the origin cold through startup.
    let world_spawn = if seed == 0 { -16_384 } else { 0 };
    let data = [
        ("DataVersion", Tag::Int(5023)),
        (
            "Version",
            Tag::Compound([("Id", Tag::Int(5023))].into_iter().collect()),
        ),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("SpawnX", Tag::Int(world_spawn)),
        ("SpawnY", Tag::Int(64)),
        ("SpawnZ", Tag::Int(world_spawn)),
        (
            "WorldGenSettings",
            Tag::Compound(generation.into_iter().collect()),
        ),
    ]
    .into_iter()
    .collect::<Compound>();
    let metadata = LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect())?;
    let path = world.join("level.dat");
    metadata.write_new(&path)?;

    write_player(world, "Tester", spawn)?;
    fs::read(path)
}

fn write_player(world: &Path, name: &str, pos: [f64; 3]) -> io::Result<()> {
    let profile = Profile::offline(name)?;
    let player = PlayerData::new_creative(
        &profile.name,
        profile.id,
        PlayerPose {
            pos,
            ..Default::default()
        },
    )?;
    let bytes = write_file(player.as_nbt()).map_err(io::Error::other)?;
    let mut encoder = GzEncoder::new(
        fs::File::create_new(player_path(world, profile.id))?,
        Compression::default(),
    );
    encoder.write_all(&bytes)?;
    encoder.finish()?;
    Ok(())
}

// Stop just before the last acknowledgement. Until it arrives the login
// cannot open a player view, so several clients can prepare independently.
fn configure(server: &LocalServer, name: &str) -> io::Result<Peer> {
    let addr = server.address();
    assert!(addr.ip().is_loopback());
    let socket = TcpStream::connect(addr)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.set_nodelay(true)?;
    let mut peer = Peer::new(socket);
    let mut handshake = b"\x89\x06\x09localhost".to_vec();
    handshake.extend(addr.port().to_be_bytes());
    handshake.push(2);
    peer.send(0, &handshake)?;
    assert!(name.is_ascii() && (1..=16).contains(&name.len()));
    let mut hello = vec![name.len() as u8];
    hello.extend_from_slice(name.as_bytes());
    hello.extend([0; 16]);
    peer.send(0, &hello)?;
    assert_eq!(peer.receive()?.id, 2);
    peer.send(3, &[])?;
    for id in [1, 13, 15] {
        let packet = peer.receive()?;
        assert_eq!(
            packet.id,
            id,
            "configuration payload {:?}",
            String::from_utf8_lossy(&packet.payload)
        );
    }
    peer.send(0, b"\x05en_us\x02\x00\x01\x7f\x01\x00\x01\x00")?;
    peer.send(7, &[0])?;
    loop {
        let packet = peer.receive()?;
        match packet.id {
            3 => break,
            4 => peer.send(4, &packet.payload)?,
            7 | 14 => {}
            other => panic!("unexpected configuration packet {other}"),
        }
    }
    Ok(peer)
}

fn connect(server: &LocalServer) -> io::Result<Peer> {
    let mut peer = configure(server, "Tester")?;
    peer.send(3, &[])?;
    Ok(peer)
}

fn varint(wire: &mut &[u8]) -> usize {
    let mut result = 0;
    for shift in (0..35).step_by(7) {
        let (byte, rest) = wire.split_first().expect("truncated VarInt");
        *wire = rest;
        result |= usize::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return result;
        }
    }
    panic!("VarInt overflow")
}

// Protocol 777 omits the array length. Values never span two longs.
fn palette(wire: &mut &[u8], count: usize, local_limit: usize, index: usize) -> usize {
    let bits = usize::from(wire[0]);
    *wire = &wire[1..];
    if bits == 0 {
        return varint(wire);
    }
    assert!(bits < 32);
    let table = if bits <= local_limit {
        let size = varint(wire);
        assert!((1..=1 << bits).contains(&size));
        (0..size).map(|_| varint(wire)).collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let per_word = 64 / bits;
    let offset = index / per_word * 8;
    let word = u64::from_be_bytes(wire[offset..offset + 8].try_into().unwrap());
    let value = ((word >> ((index % per_word) * bits)) & ((1 << bits) - 1)) as usize;
    *wire = &wire[count.div_ceil(per_word) * 8..];
    if table.is_empty() {
        value
    } else {
        table[value]
    }
}

// Decode the actual client terrain independently of the world readback.
fn marker_state(payload: &[u8]) -> usize {
    wire_state(payload, EDIT)
}

fn wire_state(payload: &[u8], at: [i32; 3]) -> usize {
    let mut wire = &payload[8..];
    assert_eq!(varint(&mut wire), 3);
    for map in [1, 4, 5] {
        assert_eq!(varint(&mut wire), map);
        let longs = varint(&mut wire);
        assert_eq!(longs, 37);
        wire = &wire[longs * 8..];
    }
    let length = varint(&mut wire);
    wire = &wire[..length];
    let [x, y, z] = at.map(|v| (v & 15) as usize);
    let mut marker = None;
    for section in -4..20 {
        wire = &wire[4..]; // Nonempty block count and fluid count.
        let block = palette(&mut wire, 4096, 8, y * 256 + z * 16 + x);
        palette(&mut wire, 64, 3, 0);
        if section == at[1] >> 4 {
            marker = Some(block);
        }
    }
    assert!(wire.is_empty());
    marker.unwrap()
}

fn confirm_spawn(peer: &mut Peer, payload: &[u8], spawn: [f64; 3]) -> io::Result<()> {
    let mut coords = payload;
    varint(&mut coords);
    for (index, expected) in spawn.iter().enumerate() {
        let start = index * 8;
        assert_eq!(
            f64::from_be_bytes(coords[start..start + 8].try_into().unwrap()),
            *expected
        );
    }
    // Acknowledge teleport ID, final position and rotation, skipping velocity.
    let id_len = payload.len() - coords.len();
    let mut reply = payload[..id_len + 24].to_vec();
    reply.extend_from_slice(&coords[48..56]);
    peer.send(0, &reply)?;
    peer.send(44, &[])
}

// Keep capture I/O on the test thread, outside generation and owner callbacks.
fn capture(dir: Option<&Path>, name: &str, bytes: &[u8]) -> io::Result<()> {
    if let Some(path) = dir {
        fs::File::create_new(path.join(name))?.write_all(bytes)?;
    }
    Ok(())
}

fn capture_chunk(
    dir: Option<&Path>,
    name: &str,
    data: &rustolia::chunk::ChunkData,
) -> io::Result<()> {
    if dir.is_some() {
        let bytes = write_file(&data.to_nbt()).map_err(io::Error::other)?;
        capture(dir, name, &bytes)?;
    }
    Ok(())
}

fn join(
    server: &LocalServer,
    expected: u32,
    dir: Option<&Path>,
    arrival: Arrival,
) -> io::Result<Peer> {
    let start = Instant::now();
    receive_join(connect(server)?, expected, dir, start, arrival)
}

fn receive_join(
    mut peer: Peer,
    expected: u32,
    dir: Option<&Path>,
    start: Instant,
    arrival: Arrival,
) -> io::Result<Peer> {
    let target = arrival.center();
    let mut accepted = false;
    let mut batch = None;
    let mut seen = false;
    while !accepted || !seen || batch.is_some() {
        assert!(start.elapsed() < TIMEOUT, "waiting for target packet");
        let packet = peer.receive()?;
        match packet.id {
            12 => assert!(batch.replace(0).is_none()),
            46 => {
                *batch.as_mut().expect("chunk outside batch") += 1;
                let data = &packet.payload;
                let x = i32::from_be_bytes(data[..4].try_into().unwrap());
                let z = i32::from_be_bytes(data[4..8].try_into().unwrap());
                if ChunkPos::new(x, z) == target {
                    assert!(!seen, "duplicate target packet");
                    seen = true;
                    let received = start.elapsed();
                    assert_eq!(marker_state(data), expected as usize);
                    capture(dir, "client.46.bin", data)?;
                    match arrival {
                        Arrival::Trial => trial::check_packet(data),
                        Arrival::Edge => edge::check_packet(data),
                        _ => {}
                    }
                    eprintln!(
                        "Login to {target:?} packet {received:?}, {} bytes, marker {expected}",
                        data.len()
                    );
                }
            }
            11 => {
                assert_eq!(
                    varint(&mut packet.payload.as_slice()),
                    batch.take().expect("batch start")
                );
                peer.send(11, &32_f32.to_be_bytes())?;
            }
            73 => {
                assert!(!accepted, "duplicate spawn");
                confirm_spawn(&mut peer, &packet.payload, arrival.spawn())?;
                accepted = true;
            }
            45 => peer.send(28, &packet.payload)?,
            32 => panic!(
                "play disconnect {:?}",
                String::from_utf8_lossy(&packet.payload)
            ),
            _ => {}
        }
    }
    Ok(peer)
}

// Continue reading while waiting for the next published pose. Otherwise the
// server can fill its send buffer before it gets to the movement packet.
fn pump(peer: &mut Peer, wait: Duration) -> io::Result<bool> {
    peer.stream().set_read_timeout(Some(wait))?;
    match peer.stream().peek(&mut [0u8; 1]) {
        Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "play closed")),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            return Ok(false);
        }
        Err(err) => return Err(err),
        Ok(_) => {}
    }
    peer.stream().set_read_timeout(Some(TIMEOUT))?;
    let packet = peer.receive()?;
    match packet.id {
        11 => peer.send(11, &32_f32.to_be_bytes())?,
        45 => peer.send(28, &packet.payload)?,
        32 => panic!(
            "play disconnect {:?}",
            String::from_utf8_lossy(&packet.payload)
        ),
        73 => panic!("unexpected teleport during movement"),
        _ => {}
    }
    Ok(true)
}

// A checkpoint asks every active play session to save. Keep consuming the
// network stream while the server waits, even when a batch arrives after
// the first quiet poll. Otherwise loopback socket backpressure can prevent
// the session from reaching its checkpoint.
fn checkpoint(server: &LocalServer, peer: &mut Peer) -> io::Result<()> {
    let start = Instant::now();
    thread::scope(|scope| {
        let save = scope.spawn(|| server.save_all(true));
        while !save.is_finished() {
            pump(peer, Duration::from_millis(50))?;
        }
        save.join().expect("checkpoint worker")?;
        eprintln!("Checkpoint completed in {:?}", start.elapsed());
        let drain = Instant::now();
        while drain.elapsed() < Duration::from_secs(2) && pump(peer, Duration::from_millis(120))? {}
        Ok(())
    })
}

fn wait_for_pose(server: &LocalServer, peer: &mut Peer, expected: [f64; 3]) -> io::Result<()> {
    let start = Instant::now();
    while !server
        .players()
        .iter()
        .any(|player| player.name == "Tester" && player.pos == expected)
    {
        assert!(
            start.elapsed() < TIMEOUT,
            "missing published pose {expected:?}"
        );
        pump(peer, Duration::from_millis(20))?;
    }
    Ok(())
}

fn tick_report(server: &LocalServer, phase: &str, target: ChunkPos) {
    let live = server.world_access().scheduler();
    assert!(live.ticket_level(target) <= ENTITY_TICKING_LEVEL);
    if let Some(m) = live.region_metrics(target) {
        eprintln!(
            "{phase} target region tick {}, 5s window {:.2} TPS, {:.3} ms/tick, {:.2}% busy",
            m.tick,
            m.tps,
            m.mspt,
            m.utilisation * 100.
        );
    }
}

fn cross_boundary(
    server: &LocalServer,
    peer: &mut Peer,
    arrival: Arrival,
    dir: Option<&Path>,
) -> io::Result<()> {
    let player = arrival.spawn();
    let step = if matches!(arrival, Arrival::Edge) {
        1.0
    } else {
        -1.0
    };
    for (outbound, x) in [(true, player[0] + step), (false, player[0])] {
        let to = [x, player[1], player[2]];
        let mut payload = Vec::new();
        for v in to {
            payload.extend_from_slice(&v.to_be_bytes());
        }
        payload.push(0);
        let start = Instant::now();
        peer.send(30, &payload)?;
        wait_for_pose(server, peer, to)?;
        eprintln!("Movement to x={x} confirmed in {:?}", start.elapsed());
        tick_report(server, "Moved", arrival.center());
        if matches!(arrival, Arrival::Edge) {
            edge::moved(server, dir, outbound)?;
        }
    }
    Ok(())
}

fn saved_tick(id: &str, [x, y, z]: [i32; 3], t: i32) -> Tag {
    Tag::Compound(
        [
            ("i", Tag::String(id.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("p", Tag::Int(0)),
            ("t", Tag::Int(t)),
        ]
        .into_iter()
        .collect(),
    )
}

// Ordered queues from the frozen Java pilot, including an existing water
// tick with zero delay. Compare again after editing, saving and restarting.
fn check_activation(chunk: &rustolia::chunk::ChunkData) {
    let fields = chunk.to_nbt();
    let Some(Tag::List(rows)) = fields.get("PostProcessing") else {
        panic!("missing postprocessing sections");
    };
    assert_eq!(rows.len(), 24);
    let remaining = rows
        .iter()
        .map(|row| match row {
            Tag::List(marks) => marks.len(),
            _ => panic!("invalid section"),
        })
        .sum::<usize>();
    assert_eq!(remaining, 0, "unprocessed terrain marks");
    let gravel = [
        (15, 2),
        (14, 3),
        (15, 3),
        (13, 4),
        (14, 4),
        (15, 4),
        (15, 5),
        (15, 6),
    ]
    .map(|(x, z)| saved_tick("minecraft:gravel", [16384 + x, 42, 16384 + z], 2));
    let water = [
        saved_tick("minecraft:water", [16397, -49, 16392], 0),
        saved_tick("minecraft:water", [16385, 22, 16397], 5),
    ];
    assert_eq!(chunk.block_ticks().unwrap(), gravel);
    assert_eq!(chunk.fluid_ticks().unwrap(), water);
}

// Read only resident columns. Serialization and file I/O stay on the test thread.
fn capture_window(server: &LocalServer, dir: &Path, center: ChunkPos) -> io::Result<()> {
    let output = dir.join("window");
    fs::create_dir(&output)?;
    for z in center.z - 1..=center.z + 1 {
        for x in center.x - 1..=center.x + 1 {
            let pos = ChunkPos::new(x, z);
            let access = server.world_access();
            let live = access.scheduler();
            let (send, recv) = mpsc::channel();
            let _task = live
                .queue_or_execute(pos, Priority::Normal, move || {
                    let _ = send.send(access.owned_chunk(pos));
                })
                .unwrap();
            let data = recv
                .recv_timeout(TIMEOUT)
                .unwrap()
                .expect("resident window");
            assert_eq!(data.pos(), pos);
            capture_chunk(Some(&output), &format!("{x}.{z}.nbt"), &data)?;
        }
    }
    Ok(())
}

// Query an already published column. A new async load here could conceal a
// missing player ticket or generate a replacement via an unrelated API.
fn check_resident(
    server: &LocalServer,
    edit: Option<u32>,
    dir: Option<&Path>,
    arrival: Arrival,
) -> io::Result<()> {
    let access = server.world_access();
    assert!(access.is_chunk_loaded(arrival.center().x, arrival.center().z));
    assert!(access.is_chunk_generated(arrival.center()));
    let (send, recv) = mpsc::channel();
    let live = access.scheduler();
    let _task = live
        .queue_or_execute(arrival.center(), Priority::Normal, move || {
            let before = access.owned_chunk(arrival.center());
            let written = edit.map(|state| access.plugin_set_block(arrival.marker(), state));
            let after = access.owned_chunk(arrival.center());
            let _ = send.send((
                access.scheduler().owns(arrival.center()),
                before,
                written,
                after,
            ));
        })
        .unwrap();
    let (owned, before, written, after) = recv.recv_timeout(TIMEOUT).unwrap();
    assert!(owned);
    let chunk = before.expect("published player column");
    assert_eq!(chunk.pos(), arrival.center());
    assert_eq!(chunk.data_version(), 5023);
    assert_eq!(*chunk.status(), "minecraft:full");
    let [x, y, z] = arrival.marker();
    assert_eq!(
        *chunk.block(x, y, z).unwrap().name(),
        if edit.is_some() { "minecraft:air" } else { GEM }
    );
    assert_eq!(written, edit.map(|_| Ok(true)));
    assert_eq!(*after.unwrap().block(x, y, z).unwrap().name(), GEM);
    capture_chunk(dir, "owner.nbt", &chunk)?;
    arrival.check(&chunk);
    Ok(())
}

fn play(
    server: &LocalServer,
    registry: &RegistrySnapshot,
    cold: bool,
    dir: Option<&Path>,
    arrival: Arrival,
) -> io::Result<()> {
    let access = server.world_access();
    let before = access.crabgen_metrics().expect("mounted CrabGen provider");
    assert_eq!(access.seed(), Some(SEED));
    assert!(!access.is_chunk_loaded(arrival.center().x, arrival.center().z));
    assert_eq!(access.is_chunk_generated(arrival.center()), !cold);
    if matches!(arrival, Arrival::Edge) {
        assert!(!access.is_chunk_loaded(edge::EAST.x, edge::EAST.z));
        assert_eq!(access.is_chunk_generated(edge::EAST), !cold);
    }
    if arrival.paused() {
        // Keep an otherwise inaccessible holder alive just to control its
        // region clock. Only player demand can generate and publish terrain.
        let live = access.scheduler();
        live.load(arrival.center()).unwrap();
        live.control(arrival.center())
            .unwrap()
            .post(rustolia::tick::Action::Pause)
            .unwrap();
        let (send, recv) = mpsc::channel();
        let _task = live
            .schedule(arrival.center(), 1, Some(1), move |task, tick| {
                if !tick.runs_game_elements {
                    task.cancel();
                    let _ = send.send(());
                }
            })
            .unwrap();
        recv.recv_timeout(TIMEOUT).unwrap();
        assert!(!access.is_chunk_loaded(arrival.center().x, arrival.center().z));
        assert_eq!(access.crabgen_metrics(), Some(before));
    }
    let expected = if cold { "minecraft:air" } else { GEM };
    let expected = registry.default_block_state(expected).unwrap();
    let mut peer = match (arrival, cold) {
        (Arrival::NeighborLeaves, true) => departure::join_survivor(server, expected)?,
        _ => join(server, expected, dir, arrival)?,
    };
    wait_for_pose(server, &mut peer, arrival.spawn())?;
    let delivered = access.crabgen_metrics().expect("live CrabGen provider");
    eprintln!("Player demand, cold={cold}: {before:?} -> {delivered:?}");
    let queue = access.peak_stream_queue().expect("live world");
    eprintln!("Player stream peak at delivery, cold={cold}: {queue}");
    if cold {
        assert!(delivered.terrain_inputs > before.terrain_inputs);
        assert!(delivered.decorated_chunks > before.decorated_chunks);
        assert!(delivered.peak_workers > 0);
        if matches!(arrival, Arrival::Trial) {
            // A single terrain window alone requires 17 by 17 start owners.
            assert!(delivered.structure_owners >= before.structure_owners + 289);
            assert!(delivered.structure_starts > before.structure_starts);
        } else {
            assert_eq!(delivered.structure_owners, 0);
            assert_eq!(delivered.structure_starts, 0);
        }
    }
    tick_report(
        server,
        if cold { "Cold" } else { "Rejoined" },
        arrival.center(),
    );
    if let Some(path) = dir {
        capture_window(server, path, arrival.center())?;
    }
    check_resident(
        server,
        cold.then(|| registry.default_block_state(GEM).unwrap()),
        dir,
        arrival,
    )?;
    if matches!(arrival, Arrival::Edge) {
        edge::observe_east(server, dir, "east-owner.nbt")?;
    }
    if cold {
        cross_boundary(server, &mut peer, arrival, dir)?;
    }

    checkpoint(server, &mut peer)?;
    drop(peer);
    let start = Instant::now();
    while !server.players().is_empty() {
        assert!(start.elapsed() < TIMEOUT, "logout timed out");
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn player_generates_edits_and_reopens_mounted_overworld() -> io::Result<()> {
    player_round_trip(Arrival::Solo, None)
}

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn frozen_player_preserves_activation_queues_on_reload() -> io::Result<()> {
    let output = std::env::var_os("CRABGEN_CAPTURE_263").map(std::path::PathBuf::from);
    player_round_trip(Arrival::Frozen, output.as_deref())
}

fn player_round_trip(arrival: Arrival, output: Option<&Path>) -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let world = root.path().join("world");
    let region = world.join("region");
    let structures = matches!(arrival, Arrival::Trial);
    let level_bytes = write_configured(&world, arrival.spawn(), SEED, structures)?;
    if let Arrival::NeighborLeaves = arrival {
        write_player(&world, "Leaver", [PLAYER[0] - 1.0, PLAYER[1], PLAYER[2]])?;
    }
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    assert_eq!(registry.protocol_version(), 777);
    assert_eq!(registry.data_version(), 5023);
    let config = format!(
        "server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nwhite-list=false\n\
        enforce-secure-profile=false\nspawn-protection=0\nlevel-name=world\n\
        level-type=minecraft:normal\nlevel-seed={SEED}\ngenerate-structures={structures}\n\
        view-distance=2\nsimulation-distance=2\n",
    );
    let properties = ServerProperties::from_bytes(config.as_bytes())?;
    assert_eq!(properties.generate_structures, structures);

    if let Some(path) = output {
        fs::create_dir(path)?;
    }
    for cold in [true, false] {
        let phase = output.map(|p| p.join(if cold { "cold" } else { "rejoin" }));
        if let Some(dir) = &phase {
            fs::create_dir(dir)?;
        }
        let server = LocalServer::with_properties(
            DedicatedWorld::resolve(root.path(), &properties)?,
            registry.clone(),
            PlaySettings {
                threshold: -1,
                ..Default::default()
            },
        )?;
        if cold {
            assert!(
                !region
                    .join(RegionPos::from(arrival.center()).name())
                    .try_exists()?
            );
        }
        let result = play(&server, &registry, cold, phase.as_deref(), arrival);
        if arrival.paused() {
            server
                .world_access()
                .scheduler()
                .unload(arrival.center())
                .unwrap();
        }
        let shutdown = server.shutdown();
        result?;
        shutdown?;

        let mut file = RegionFile::open(&region, arrival.center().into())?;
        let chunk = file.read_chunk(arrival.center())?.expect("saved terrain");
        let [x, y, z] = arrival.marker();
        assert_eq!(chunk.pos(), arrival.center());
        assert_eq!(chunk.data_version(), 5023);
        assert_eq!(*chunk.status(), "minecraft:full");
        assert_eq!(*chunk.block(x, y, z).unwrap().name(), GEM);
        assert_eq!(fs::read(world.join("level.dat"))?, level_bytes);
        capture_chunk(phase.as_deref(), "persisted.nbt", &chunk)?;
        arrival.check(&chunk);
        if matches!(arrival, Arrival::Edge) {
            edge::saved(&mut file, phase.as_deref())?;
        }
    }
    Ok(())
}
