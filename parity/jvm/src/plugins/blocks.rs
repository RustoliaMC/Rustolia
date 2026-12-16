//! A block reference is only a coordinate. Every access must independently
//! prove ownership on the calling thread, even for references obtained earlier.
//! Java supplies a vanilla runtime state ID, never a pointer to JVM memory.
//! No chunk generation, physics, entity updates or disk persistence here.

use super::{ChunkPos, EAST, NEARBY, SESSION, Storage, WEST, ffi};
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::ChunkIds;
use rustolia::registry::RegistrySnapshot;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;

pub(super) const WRONG_OWNER: i32 = -2;
const BREAK: i32 = -1;

#[derive(Clone, Copy)]
struct Preview {
    position: [i32; 3],
    state: i32,
}

thread_local! {
    // Bukkit exposes the proposed placement through event.getBlock() and
    // world lookups. The palette stays unchanged until dispatch succeeds.
    static PREVIEW: Cell<Option<Preview>> = const { Cell::new(None) };
}

pub(super) struct Blocks {
    registry: RegistrySnapshot,
    chunks: HashMap<ChunkPos, Mutex<ChunkData>>,
}

impl Blocks {
    pub(super) fn load() -> Option<Self> {
        let registry = RegistrySnapshot::load(std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")?)
            .inspect_err(|err| eprintln!("Plugin registry load failed: {err}"))
            .ok()?;
        let mut chunks = HashMap::new();
        for pos in [WEST, NEARBY, EAST] {
            let chunk = ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains").ok()?;
            chunks.insert(pos, Mutex::new(chunk));
        }
        Some(Self { registry, chunks })
    }

    // Verify the stored names and properties independently of the ID mapping.
    // This runs after all workers have joined, never during plugin upcalls.
    pub(super) fn verify_after_shutdown(&self) -> Option<()> {
        for (pos, x, y, z, expected) in [
            (
                WEST,
                4,
                64,
                5,
                BlockState::new("minecraft:oak_log").with_property("axis", "x"),
            ),
            (WEST, 4, 65, 5, BlockState::new("minecraft:air")),
            (
                NEARBY,
                127,
                -64,
                15,
                BlockState::new("minecraft:diamond_block"),
            ),
            (EAST, 1540, 64, 5, BlockState::new("minecraft:gold_block")),
        ] {
            let nbt = self.chunks.get(&pos)?.lock().ok()?.to_nbt();
            let restored = ChunkData::from_nbt(nbt).ok()?;
            assert_eq!(restored.block(x, y, z)?, &expected, "chunk {pos:?}");
        }
        Some(())
    }
}

fn access(
    pos: ChunkPos,
    operation: impl FnOnce(&RegistrySnapshot, &mut ChunkData) -> Option<i32>,
) -> Option<i32> {
    let (live, blocks) = {
        let slot = SESSION.lock().ok()?;
        let session = slot.as_ref()?;
        let Storage::Fixture(blocks) = &session.storage else {
            return None;
        };
        (session.live.clone(), blocks.clone())
    };
    if !live.owns(pos) {
        return Some(WRONG_OWNER);
    }
    let mut chunk = blocks.chunks.get(&pos)?.lock().ok()?;
    operation(&blocks.registry, &mut chunk)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_chunk_at(x: i32, z: i32) -> i32 {
    ffi(|| access(ChunkPos::new(x, z), |_, _| Some(0)))
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_block_get(x: i32, y: i32, z: i32) -> i32 {
    ffi(|| {
        access(ChunkPos::new(x >> 4, z >> 4), |registry, chunk| {
            if let Some(edit) = PREVIEW.get()
                && edit.position == [x, y, z]
            {
                return Some(edit.state);
            }
            i32::try_from(registry.block_id(chunk.block(x, y, z)?)?).ok()
        })
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_block_set(x: i32, y: i32, z: i32, id: i32) -> i32 {
    ffi(|| {
        if PREVIEW.get().is_some_and(|edit| edit.position == [x, y, z]) {
            return None;
        }
        set(x, y, z, id)
    })
}

fn set(x: i32, y: i32, z: i32, id: i32) -> Option<i32> {
    access(ChunkPos::new(x >> 4, z >> 4), |registry, chunk| {
        let id = u32::try_from(id).ok()?;
        let state = registry.block_state(id)?;
        let block = state.pairs().fold(
            BlockState::new(state.name.as_str()),
            |block, (key, value)| block.with_property(key, value),
        );
        let previous = chunk.set_block(x, y, z, block).ok()?;
        Some(i32::from(registry.block_id(&previous)? != id))
    })
}

/// Run one synchronous player action. The callback receives the replaced
/// state ID, returns bit 0 for cancellation and bit 1 for build denial,
/// and must stay live through this call. Other results abort the edit.
/// Direct plugin setType calls do not generate player events.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_block_action(
    x: i32,
    y: i32,
    z: i32,
    proposed: i32,
    dispatch: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    ffi(|| {
        let dispatch = dispatch?;
        if PREVIEW.get().is_some() {
            return None;
        }
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let next = access(pos, |registry, _| {
            if proposed == BREAK {
                i32::try_from(registry.default_block_state("minecraft:air")?).ok()
            } else {
                registry.block_state(u32::try_from(proposed).ok()?)?;
                Some(proposed)
            }
        })?;
        if next < 0 {
            return Some(next);
        }
        let old = rustolia_plugin_block_get(x, y, z);
        if old < 0 {
            return Some(old);
        }
        PREVIEW.set(Some(Preview {
            position: [x, y, z],
            state: if proposed == BREAK { old } else { next },
        }));
        // Neither the registration nor chunk mutex can be held during the
        // upcall. Listeners synchronously read both this and adjacent blocks.
        let result = dispatch(old);
        PREVIEW.set(None);
        match result {
            0 => match set(x, y, z, next)? {
                0 | 1 => Some(0),
                error => Some(error),
            },
            1..=3 => Some(result),
            _ => None,
        }
    })
}
