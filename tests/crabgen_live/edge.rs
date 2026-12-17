//! Seed 12345, normal Overworld, no structures. The 26.3 edge replay
//! (live263_edge.py, edge.json v3) matches four frozen vanilla squares.
//! CRABGEN_EDGE_CAPTURE_263 optionally names a new directory for both sessions.

use super::{
    Arrival, ChunkPos, LocalServer, Priority, RegionFile, TIMEOUT, Tag, capture_chunk,
    check_resident, io, mpsc, player_round_trip, saved_tick as tick, tick_report, wire_state,
};
use rustolia::chunk::ChunkData;
use std::path::{Path, PathBuf};

pub(super) const SOURCE: ChunkPos = ChunkPos::new(1036, 1015);
pub(super) const EAST: ChunkPos = ChunkPos::new(1037, 1015);

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn frozen_edge_callbacks_survive_restart() -> io::Result<()> {
    let output = std::env::var_os("CRABGEN_EDGE_CAPTURE_263").map(PathBuf::from);
    player_round_trip(Arrival::Edge, output.as_deref())
}

fn bubbles() -> impl Iterator<Item = [i32; 3]> {
    (-1..=1)
        .map(|y| [16_591, y, 16_249])
        .chain((13..=16).map(|y| [16_580, y, 16_252]))
}

pub(super) fn check_packet(data: &[u8]) {
    // The Java 26.3 protocol-777 state for bubble_column[drag=true].
    for at in bubbles() {
        assert_eq!(wire_state(data, at), 18_651, "bubble packet at {at:?}");
    }
}

fn check_full(chunk: &ChunkData, pos: ChunkPos) {
    assert_eq!(chunk.pos(), pos);
    assert_eq!(chunk.data_version(), 5023);
    assert_eq!(*chunk.status(), "minecraft:full");
    assert_eq!(
        chunk.to_nbt().get("PostProcessing"),
        Some(&Tag::List(vec![Tag::List(vec![]); 24])),
        "unprocessed marks at {pos:?}"
    );
}

fn water(chunk: ChunkPos, [x, y, z]: [i32; 3]) -> Tag {
    tick(
        "minecraft:water",
        [chunk.x * 16 + x, y, chunk.z * 16 + z],
        5,
    )
}

fn source_water() -> Vec<Tag> {
    // Local X/Z and absolute Y, in first-accepted order. The three east
    // requests belong only to EAST. Lichen ticks occur between and after
    // the two downward bubble columns.
    let mut positions = vec![
        [14, -1, 9],
        [15, -1, 8],
        [15, 0, 9],
        [14, 0, 9],
        [15, 0, 8],
        [15, 0, 10],
        [15, -1, 9],
        [15, 1, 9],
        [14, 1, 9],
        [15, 1, 8],
        [15, 1, 10],
        [7, -10, 9],
        [3, 13, 12],
        [5, 13, 12],
        [4, 13, 13],
    ];
    for y in 14..=16 {
        positions.extend([[4, y, 12], [3, y, 12], [5, y, 12], [4, y, 11], [4, y, 13]]);
        if y == 14 {
            positions.push([4, 13, 12]);
        }
    }
    positions.extend([[12, 8, 15], [0, 30, 3]]);
    positions.into_iter().map(|at| water(SOURCE, at)).collect()
}

pub(super) fn verify_source(chunk: &ChunkData) {
    check_full(chunk, SOURCE);
    for [x, y, z] in bubbles() {
        let block = chunk.block(x, y, z).unwrap();
        assert_eq!(*block.name(), "minecraft:bubble_column");
        assert!(block.property("drag").is_none_or(|value| *value == "true"));
    }
    let blocks = [
        tick("minecraft:bubble_column", [16_591, 1, 16_249], 5),
        tick("minecraft:bubble_column", [16_591, 0, 16_249], 5),
        tick("minecraft:gravel", [16_578, 14, 16_250], 2),
        tick("minecraft:gravel", [16_579, 14, 16_250], 2),
    ];
    assert_eq!(chunk.block_ticks().unwrap(), blocks);
    assert_eq!(chunk.fluid_ticks().unwrap(), source_water());
}

fn verify_east(chunk: &ChunkData) {
    check_full(chunk, EAST);
    assert_eq!(chunk.block_ticks().unwrap(), []);
    // West-side callback attempts 1, 5 and 11 precede all local visits.
    let incoming = [[0, -1, 9], [0, 0, 9], [0, 1, 9]];
    let local = [[2, 7, 12], [4, 7, 14], [5, 3, 8]];
    let expected: Vec<_> = incoming
        .into_iter()
        .chain(local)
        .map(|at| water(EAST, at))
        .collect();
    assert_eq!(chunk.fluid_ticks().unwrap(), expected);
    for [x, y, z] in incoming {
        let block = chunk.block(EAST.x * 16 + x, y, EAST.z * 16 + z).unwrap();
        assert_eq!(*block.name(), "minecraft:water");
        assert!(block.property("level").is_none_or(|value| *value == "0"));
    }
    for [x, y, z] in local {
        let block = chunk.block(EAST.x * 16 + x, y, EAST.z * 16 + z).unwrap();
        assert_eq!(*block.name(), "minecraft:glow_lichen");
        assert!(
            block
                .property("waterlogged")
                .is_some_and(|value| *value == "true")
        );
    }
}

// Read the actual published owner on its tick thread. An async chunk request
// here could generate a replacement and hide a missing player handoff.
pub(super) fn observe_east(server: &LocalServer, dir: Option<&Path>, file: &str) -> io::Result<()> {
    let access = server.world_access();
    assert!(access.is_chunk_loaded(EAST.x, EAST.z));
    let live = access.scheduler();
    let (send, recv) = mpsc::channel();
    let _task = live
        .queue_or_execute(EAST, Priority::Normal, move || {
            let _ = send.send((access.scheduler().owns(EAST), access.owned_chunk(EAST)));
        })
        .unwrap();
    let (owns, snapshot) = recv.recv_timeout(TIMEOUT).expect("east owner timeout");
    assert!(owns);
    let chunk = snapshot.expect("missing east owner");
    assert!(live.ticking_state(EAST).is_some_and(|(_, frozen)| frozen));
    eprintln!(
        "{file} east owner {EAST:?} ticket={}",
        live.ticket_level(EAST)
    );
    capture_chunk(dir, file, &chunk)?;
    verify_east(&chunk);
    Ok(())
}

pub(super) fn moved(server: &LocalServer, dir: Option<&Path>, outbound: bool) -> io::Result<()> {
    let name = if outbound {
        tick_report(server, "Crossed east", EAST);
        "east-crossed.nbt"
    } else {
        "east-returned.nbt"
    };
    observe_east(server, dir, name)?;
    check_resident(server, None, None, Arrival::Edge)
}

pub(super) fn saved(file: &mut RegionFile, dir: Option<&Path>) -> io::Result<()> {
    let chunk = file.read_chunk(EAST)?.expect("saved east receiver");
    capture_chunk(dir, "east-persisted.nbt", &chunk)?;
    verify_east(&chunk);
    Ok(())
}
