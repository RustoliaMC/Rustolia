//! JVM contract probes. Numeric identifiers refer to regions, plugins and
//! callbacks. Rust owns tick state. Java retains its plugin objects and
//! keeps the callback stubs live through worker shutdown.

pub mod api_bridge;
mod commands;
mod components;
mod live;
mod plugins;
mod rules;
mod services;

#[path = "live/login.rs"]
mod login;

// SAFETY: These symbols use scalar arguments and a callback valid through
// server shutdown. The active login exchange never exposes native pointers.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_login_events(callback: Option<login::Dispatch>) -> i32 {
    plugins::ffi(|| {
        Some(i32::from(plugins::install_login_events(login::events(
            callback?,
        ))))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_login_word(offset: i32) -> i64 {
    login::word(offset)
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_login_kick(
    id: i32,
    result: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    plugins::ffi(|| login::write(id, result, offset, word, count))
}

// SAFETY: this library owns these symbols with primitive-only arguments or
// synchronous callbacks that are never retained.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_loaded(dimension: i32, cx: i32, cz: i32) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_loaded(dimension, cx, cz))
}

/// Stream big-endian pairs of signed chunk coordinates through the byte visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_loaded_chunks(
    dimension: i32,
    visit: Option<extern "C" fn(i32, i32, i64)>,
) -> i32 {
    plugins::ffi(|| api_bridge::world::loaded_chunks(dimension, visit?))
}

/// Stream big-endian TPS, MSPT, or timing history words through the byte visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_tick_metrics(
    kind: i32,
    visit: Option<extern "C" fn(i32, i32, i64)>,
) -> i32 {
    plugins::ffi(|| api_bridge::scheduling::tick_metrics(kind, visit?))
}

/// Validate the preconditions before Java dispatches the cancellable event.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_unload_check(dimension: i32) -> i32 {
    plugins::ffi(|| api_bridge::world::world_unload_check(dimension))
}

/// On acceptance, the worker retires the dimension and posts its completion
/// to the global tick. The host keeps the callback alive through shutdown.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_unload(
    dimension: i32,
    save: i32,
    token: i64,
    complete: Option<extern "C" fn(i64, i32)>,
) -> i32 {
    plugins::ffi(|| api_bridge::world::world_unload(dimension, save, token, complete?))
}

// SAFETY: this library owns these C ABI symbols. The visitor is synchronous.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_ticket(
    dimension: i32,
    x: i32,
    z: i32,
    operation: i32,
    plugin: i32,
) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_ticket(dimension, x, z, operation, plugin))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_force(
    dimension: i32,
    x: i32,
    z: i32,
    operation: i32,
) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_force(dimension, x, z, operation))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_ticket_rows(
    dimension: i32,
    x: i32,
    z: i32,
    kind: i32,
    visit: Option<extern "C" fn(i32, i32, i32)>,
) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_ticket_rows(dimension, x, z, kind, visit?))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_entity_check_owner(dimension: i32, id: i32) -> i32 {
    plugins::ffi(|| api_bridge::entities::entity_check_owner(dimension, id))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_teleport_entity(
    dimension: i32,
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::teleport_entity(dimension, id, [x, y, z], yaw, pitch))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_mob_equipment_read(
    dimension: i32,
    id: i32,
    slot: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::mob_equipment_read(dimension, id, slot, visit?))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_mob_equipment_write(
    dimension: i32,
    id: i32,
    slot: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::mob_equipment_write(dimension, id, slot, length, read))
}

// SAFETY: this library owns these C ABI symbols and never retains either callback.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_pdc_read(
    kind: i32,
    dimension: i32,
    x: i32,
    z: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::persistent_data::read(kind, dimension, x, z, visit?))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_pdc_write(
    kind: i32,
    dimension: i32,
    x: i32,
    z: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::persistent_data::write(kind, dimension, x, z, length, read))
}

/// Read the selected fields of a supported placed tile as anonymous NBT.
/// SAFETY: this library owns this symbol and never retains the visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_tile_read(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::tiles::read(dimension, [x, y, z], state_id, visit?))
}

/// Commit a bounded tile update on its chunk owner.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_tile_write(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    update: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::tiles::write(dimension, [x, y, z], state_id, update, length, read))
}

/// Stream a container's 27 stacks to a synchronous word visitor.
/// SAFETY: this library owns this symbol and never retains the visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_container_read(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::containers::read(dimension, [x, y, z], state_id, visit?))
}

/// Edit one slot, or pass slot -1 for a bulk commit. Update is -1 for an
/// inventory edit, 0 for a snapshot update, or 1 for a forced snapshot update.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_container_write(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    slot: i32,
    update: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| {
        api_bridge::containers::write(dimension, [x, y, z], state_id, slot, update, length, read)
    })
}

/// Stream resident entities to a synchronous row visitor. ID zero enumerates.
/// SAFETY: this library owns this symbol and never retains the visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_entity_views(
    dimension: i32,
    id: i32,
    words: Option<api_bridge::containers::VisitWord>,
    row: Option<api_bridge::entities::VisitEntityRow>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::entity_views(dimension, id, words, row))
}

/// Copy nearby player IDs and return the total number of matches.
///
/// # Safety
/// When `max_out` is positive, `out_ids` must point to writable, aligned
/// storage for at least `max_out` consecutive i32 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_plugin_api_nearby_players(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    max_distance_sq: f64,
    out_ids: *mut i32,
    max_out: i32,
) -> i32 {
    // SAFETY: The output buffer contract is the same for this helper.
    unsafe {
        write_player_ids(out_ids, max_out, || {
            api_bridge::entities::nearby_players(dimension, [x, y, z], max_distance_sq)
        })
    }
}

/// Copy the player IDs in a resident column and return the total count.
///
/// # Safety
/// When `max_out` is positive, `out_ids` must point to writable, aligned
/// storage for at least `max_out` consecutive i32 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_plugin_api_players_in_chunk(
    dimension: i32,
    cx: i32,
    cz: i32,
    out_ids: *mut i32,
    max_out: i32,
) -> i32 {
    // SAFETY: The output buffer contract is the same for this helper.
    unsafe {
        write_player_ids(out_ids, max_out, || {
            api_bridge::entities::players_in_chunk(dimension, cx, cz)
        })
    }
}

unsafe fn write_player_ids(
    out_ids: *mut i32,
    max_out: i32,
    lookup: impl FnOnce() -> Option<Vec<i32>> + std::panic::UnwindSafe,
) -> i32 {
    plugins::ffi(|| {
        let capacity = usize::try_from(max_out).ok()?;
        if capacity != 0 && (out_ids.is_null() || !out_ids.is_aligned()) {
            return None;
        }
        let ids = lookup()?;
        let count = i32::try_from(ids.len()).ok()?;
        let len = ids.len().min(capacity);
        if len != 0 {
            // SAFETY: The caller provides writable storage, separate from the owned Vec.
            unsafe { std::ptr::copy_nonoverlapping(ids.as_ptr(), out_ids, len) };
        }
        Some(count)
    })
}

#[cfg(test)]
fn test_nearby_players(
    dimension: i32,
    [x, y, z]: [f64; 3],
    max_distance_sq: f64,
    output: &mut [i32],
) -> i32 {
    let (pointer, capacity) = if output.is_empty() {
        (std::ptr::null_mut(), 0)
    } else {
        (output.as_mut_ptr(), i32::try_from(output.len()).unwrap())
    };
    // SAFETY: The slice is writable for the advertised capacity.
    unsafe {
        rustolia_plugin_api_nearby_players(dimension, x, y, z, max_distance_sq, pointer, capacity)
    }
}

#[cfg(test)]
mod player_id_ffi_tests {
    #[test]
    fn player_id_buffer_returns_total_without_writing_past_capacity() {
        let mut output = [0; 3];
        // SAFETY: The output array has three writable slots.
        assert_eq!(
            unsafe { crate::write_player_ids(output.as_mut_ptr(), 2, || Some(vec![3, 5, 7])) },
            3
        );
        assert_eq!(output, [3, 5, 0]);
        // SAFETY: No output space is needed for a count-only query.
        assert_eq!(
            unsafe { crate::write_player_ids(std::ptr::null_mut(), 0, || Some(vec![3])) },
            1
        );
        // SAFETY: The output array has three writable slots.
        assert_eq!(
            unsafe { crate::write_player_ids(output.as_mut_ptr(), 3, || Some(Vec::new())) },
            0
        );
        assert_eq!(output, [3, 5, 0]);
    }
}

/// Stream entity views in one resident column. The visitor is synchronous.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_entity_views_in_chunk(
    dimension: i32,
    cx: i32,
    cz: i32,
    words: Option<api_bridge::containers::VisitWord>,
    row: Option<api_bridge::entities::VisitEntityRow>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::entity_views_in_chunk(dimension, cx, cz, words, row))
}

/// Stream overlapping resident entity views. The visitor is synchronous.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_entity_views_in_box(
    dimension: i32,
    min_x: f64,
    min_y: f64,
    min_z: f64,
    max_x: f64,
    max_y: f64,
    max_z: f64,
    words: Option<api_bridge::containers::VisitWord>,
    row: Option<api_bridge::entities::VisitEntityRow>,
) -> i32 {
    plugins::ffi(|| {
        api_bridge::entities::entity_views_in_box(
            dimension,
            [min_x, min_y, min_z],
            [max_x, max_y, max_z],
            words,
            row,
        )
    })
}

/// Mutate entity metadata on its tick owner.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_edit_entity(
    dimension: i32,
    id: i32,
    field: i32,
    value: i32,
    read: Option<api_bridge::entities::ReadName>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::edit_entity(dimension, id, field, value, read))
}

/// Spawn a live lightning bolt on the destination's region owner.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_strike_lightning(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    effect_only: i32,
) -> i32 {
    plugins::ffi(|| api_bridge::world::strike_lightning(dimension, [x, y, z], effect_only))
}

/// Create an explosion on the destination's region owner.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_create_explosion(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    power: f32,
    set_fire: i32,
    break_blocks: i32,
    source_id: i32,
    source_high: i64,
    source_low: i64,
    source_flags: i32,
    cause_id: i32,
    cause_high: i64,
    cause_low: i64,
) -> i32 {
    plugins::ffi(|| {
        if source_id < 0 || cause_id < 0 || source_flags & !3 != 0 {
            return None;
        }
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&source_high.to_be_bytes());
        uuid[8..].copy_from_slice(&source_low.to_be_bytes());
        let mut cause_uuid = [0; 16];
        cause_uuid[..8].copy_from_slice(&cause_high.to_be_bytes());
        cause_uuid[8..].copy_from_slice(&cause_low.to_be_bytes());
        if (source_id == 0) != (uuid == [0; 16])
            || (cause_id == 0) != (cause_uuid == [0; 16])
            || source_id == 0 && (source_flags != 0 || cause_id != 0)
        {
            return None;
        }
        let source = (source_id != 0).then_some(rustolia::play::PluginExplosionSource {
            id: source_id,
            uuid,
            exclude: source_flags & 1 != 0,
            tnt: source_flags & 2 != 0,
            causing: (cause_id != 0).then_some((cause_id, cause_uuid)),
            actor: None,
            cause_actor: None,
        });
        api_bridge::world::create_explosion(dimension, [x, y, z], power, set_fire, break_blocks, source)
    })
}

// SAFETY: this library owns these symbols. Both cooldown callbacks are synchronous.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_biome(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    id: i32,
) -> i32 {
    plugins::ffi(|| api_bridge::world::biome(dimension, [x, y, z], id))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_cooldown(
    id: i32,
    ticks: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
    decide: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    plugins::ffi(|| {
        let read = read?;
        let group = plugins::bridge_text(length, 32767, |offset| read(offset))?;
        api_bridge::players::cooldown(id, &group, ticks, decide)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_update_inventory(id: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::update_inventory(id))
}

/// Read a signed player-state value. Widening leaves room for a failure sentinel.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_state(id: i32, field: i32) -> i64 {
    catch_unwind(|| api_bridge::players::state(id, field))
        .ok()
        .flatten()
        .map_or(i64::MIN, i64::from)
}

/// Queue a player-state edit on the current owner.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_edit_state(id: i32, field: i32, value: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::edit_state(id, field, value))
}

/// The owner listener runs synchronously before the change is accepted.
// SAFETY: this library owns this symbol and never retains the callback.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_change_gamemode(
    id: i32,
    mode: i32,
    decide: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::change_game_mode(id, mode, decide))
}

// SAFETY: this library owns this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_previous_gamemode(id: i32) -> i32 {
    plugins::ffi(|| api_bridge::entities::previous_game_mode(id))
}

// SAFETY: this library owns this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_select_slot(id: i32, slot: i32) -> i32 {
    plugins::ffi(|| live::inventory::select_slot(id, slot))
}

// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_stacks(
    id: i32,
    mask: i64,
    silent: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::set_stacks(id, mask, silent, length, read))
}

/// Queue a delimited stack or clear operation on the player owner.
// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_stack(
    id: i32,
    slot: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::set_stack(id, slot, length, read))
}

/// Drop a delimited stack on the destination region owner.
// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_drop_stack(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    natural: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| {
        let natural = match natural {
            0 => false,
            1 => true,
            _ => return None,
        };
        api_bridge::entities::drop_stack(dimension, [x, y, z], natural, length, read)
    })
}

/// Visit one coherent snapshot of the player's velocity.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_velocity(
    id: i32,
    visit: Option<api_bridge::players::VisitVelocity>,
) -> i32 {
    plugins::ffi(|| api_bridge::players::velocity(id, visit?))
}

/// Read the last measured keepalive latency in milliseconds for one login.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_ping(id: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::ping(id))
}

/// Validate ownership before dispatching a Java player event.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_check_owner(id: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::check_owner(id))
}

/// Queue the accepted velocity on the current owner.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_velocity(id: i32, x: f64, y: f64, z: f64) -> i32 {
    plugins::ffi(|| api_bridge::players::set_velocity(id, [x, y, z]))
}

/// Read health with pending owner damage applied to the live snapshot.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_projected_health(id: i32) -> f64 {
    std::panic::catch_unwind(|| api_bridge::players::health(id))
        .ok()
        .flatten()
        .unwrap_or(f64::NAN)
}

/// Queue the final amount accepted by the Bukkit damage event.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_damage(id: i32, amount: f64, source: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::damage(id, amount, source))
}

/// Check the simulation mob's region before dispatching a Bukkit event.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_mob_check_owner(dimension: i32, id: i32) -> i32 {
    plugins::ffi(|| api_bridge::entities::mob_check_owner(dimension, id))
}

/// Set a simulation mob's health in its owning region.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_mob_set_health(dimension: i32, id: i32, health: f64) -> i32 {
    plugins::ffi(|| api_bridge::entities::mob_set_health(dimension, id, health))
}

/// Apply the final amount accepted by the Bukkit damage event.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_mob_damage(
    dimension: i32,
    id: i32,
    amount: f64,
    source: i32,
) -> i32 {
    plugins::ffi(|| api_bridge::entities::mob_damage(dimension, id, amount, source))
}

/// Queue the selected hand's swing on the current owner.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_swing(id: i32, hand: i32) -> i32 {
    plugins::ffi(|| api_bridge::players::swing(id, hand))
}

/// Visit a live effect snapshot. A type of -1 visits every effect. Layers arrive deepest first.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_effects(
    id: i32,
    effect: i32,
    visit: Option<api_bridge::effects::Visit>,
) -> i32 {
    plugins::ffi(|| api_bridge::effects::read(id, effect, visit?))
}

/// Propose a plugin add, remove, or clear. The upcall returns an override or veto.
// SAFETY: this library owns this symbol with this primitive-only C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_edit_effect(
    id: i32,
    op: i32,
    effect: i32,
    duration: i32,
    packed: i32,
    decide: Option<api_bridge::effects::Decide>,
) -> i32 {
    plugins::ffi(|| api_bridge::effects::edit(id, op, effect, duration, packed, decide?))
}

use rustolia::region::{ChunkPos, RegionId};
use rustolia::scheduler::Scheduler;
use rustolia::tick::{Action, TickRate, TickSender};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::panic::catch_unwind;
use std::sync::{LazyLock, Mutex};

static CONTROLS: LazyLock<Mutex<HashMap<RegionId, TickSender>>> = LazyLock::new(Default::default);

struct Registrations(Vec<RegionId>);

impl Drop for Registrations {
    fn drop(&mut self) {
        let mut controls = CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
        for id in &self.0 {
            controls.remove(id);
        }
    }
}

// SAFETY: this library owns the rustolia_post symbol, with this exact C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_post(id: i64, action: i32, ticks: i32) -> i32 {
    let message = match action {
        0 => Action::Pause,
        1 => Action::Play,
        2 => Action::Sprint(i64::from(ticks)),
        3 => Action::Walk,
        _ => return -1,
    };
    let Ok(controls) = CONTROLS.lock() else {
        return -1;
    };
    match controls.get(&(id as RegionId)) {
        Some(sender) if sender.post(message).is_ok() => 0,
        _ => -1,
    }
}

type Visit = extern "C" fn(i64, i64, i32, i32);

/// The JVM keeps the callback alive until this synchronous call returns.
/// The callback must be callable concurrently and must never unwind.
// SAFETY: this library owns the rustolia_run_demo symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_run_demo(visit: Option<Visit>) -> i32 {
    let Some(visit) = visit else { return -1 };
    let result = catch_unwind(|| {
        let mut world = Scheduler::new(4, TickRate::new(100.0).unwrap());
        let mut registrations = Registrations(Vec::new());
        for x in [0, 96] {
            let chunk = ChunkPos::new(x, 0);
            let id = world.load(chunk).unwrap();
            registrations.0.push(id);
            CONTROLS
                .lock()
                .unwrap()
                .insert(id, world.control(chunk).unwrap());
        }
        // No registry lock is held while Java executes or posts actions.
        world.run_ticks(5, NonZeroUsize::new(2).unwrap(), |tick| {
            visit(
                tick.region as i64,
                tick.number,
                i32::from(tick.runs_game_elements),
                i32::from(tick.sprinting),
            );
        });
    });
    if result.is_ok() { 0 } else { -1 }
}

/// Open a plugin menu with a synchronous payload reader. The dispatch
/// callback must remain valid until the live session shuts down.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_menu_open(
    id: i32,
    token: i32,
    kind: i32,
    size: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
    dispatch: Option<commands::Dispatch>,
) -> i32 {
    api_bridge::menus::open(id, token, kind, size, length, read, dispatch)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_menu_close(id: i32, token: i32) -> i32 {
    api_bridge::menus::close(id, token)
}

// SAFETY: the stack reader is called synchronously and never retained.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_menu_cursor(
    id: i32,
    token: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    api_bridge::menus::cursor(id, token, length, read)
}

/// Read or update whitelist configuration (boolean inputs are 0 or 1).
/// SAFETY: this library owns the symbol and its ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_admission_control(op: i32, value: i32) -> i32 {
    plugins::ffi(|| api_bridge::admission::control(op, value))
}

/// Read or edit one identity. The reader is called synchronously in 8-byte words.
/// SAFETY: this library owns the symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_admission_edit(
    op: i32,
    kind: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::admission::edit(op, kind, length, read?))
}

/// Stream each whitelist or ban row to a synchronous visitor.
/// SAFETY: this library owns the symbol and never retains the visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_admission_entries(
    kind: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::admission::entries(kind, visit?))
}

// SAFETY: primitive arguments and synchronous read/visit callbacks.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_advancement_definition(
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
    visit: Option<extern "C" fn(i32, i32, i64)>,
) -> i32 {
    plugins::ffi(|| {
        let key = if length == 0 {
            None
        } else {
            let read = read?;
            Some(plugins::bridge_text(length, 32767, |at| read(at))?)
        };
        api_bridge::advancements::definitions(key.as_deref(), visit?)
    })
}

// SAFETY: primitive arguments and synchronous read/visit callbacks.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_advancement_progress(
    id: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
    visit: Option<extern "C" fn(i32, i32, i64)>,
) -> i32 {
    plugins::ffi(|| {
        let read = read?;
        let key = plugins::bridge_text(length, 32767, |at| read(at))?;
        api_bridge::advancements::progress(id, &key, visit?)
    })
}

// SAFETY: primitive arguments and a synchronous input callback.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_advancement_change(
    id: i32,
    grant: i32,
    key_len: i32,
    criterion_len: i32,
    read: Option<extern "C" fn(i32, i32) -> i32>,
) -> i32 {
    plugins::ffi(|| {
        if !matches!(grant, 0 | 1) {
            return None;
        }
        let read = read?;
        let key = plugins::bridge_text(key_len, 32767, |at| read(0, at))?;
        let criterion = plugins::bridge_text(criterion_len, 32767, |at| read(1, at))?;
        api_bridge::advancements::change(id, &key, &criterion, grant == 1)
    })
}

// SAFETY: all callbacks are synchronous and the library owns these symbols.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_recipe_keys(
    id: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::player_storage::recipe_keys(id, visit?))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_recipe(
    id: i32,
    op: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
    decide: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    plugins::ffi(|| {
        if id < 0 {
            if decide.is_some() {
                return None;
            }
            let read = read?;
            let input = plugins::bridge_text(length, 256 * 1024, |at| read(at))?;
            return api_bridge::player_storage::server_storage(id, op, &input);
        }
        if (op == 1) != decide.is_some() {
            return None;
        }
        let read = read?;
        let key = plugins::bridge_text(length, 32767, |at| read(at))?;
        api_bridge::player_storage::recipe(id, op, &key, |notify| {
            decide.map_or(-1, |callback| callback(i32::from(notify)))
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_respawn(
    id: i32,
    visit: Option<api_bridge::containers::VisitWord>,
) -> i32 {
    plugins::ffi(|| api_bridge::player_storage::respawn(id, visit?))
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_respawn(
    id: i32,
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    yaw: f32,
    pitch: f32,
    forced: i32,
) -> i32 {
    plugins::ffi(|| {
        api_bridge::player_storage::set_respawn(id, dimension, [x, y, z], [yaw, pitch], forced)
    })
}

// SAFETY: primitive-only arguments.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_generated(dimension: i32, x: i32, z: i32) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_generated(dimension, x, z))
}

// SAFETY: the host retains the completion callback until all terrain and region workers join.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_chunk_async(
    dimension: i32,
    x: i32,
    z: i32,
    flags: i32,
    token: i64,
    complete: Option<extern "C" fn(i64, i32)>,
) -> i32 {
    plugins::ffi(|| api_bridge::world::world_chunk_async(dimension, x, z, flags, token, complete))
}

/// Exchange a world request on the calling thread. Entity initialization
/// uses the optional callback pair before publication.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_world_exchange(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    mode: i32,
    length: i32,
    read: Option<api_bridge::menus::ReadWord>,
    visit: Option<api_bridge::containers::VisitWord>,
    initialize: Option<extern "C" fn() -> i32>,
    edits: Option<api_bridge::menus::ReadWord>,
) -> i32 {
    plugins::ffi(|| {
        if mode >= 16 {
            if ![x, y, z].into_iter().all(|n| n == f64::from(n as i32)) {
                return None;
            }
            return api_bridge::world::world_operation(
                dimension, mode - 16, [x as i32, y as i32, z as i32], length, read?, visit?,
            );
        }
        api_bridge::world::spawn_initialized(
            dimension,
            rustolia::auxiliary::EntityPose {
                pos: [x, y, z],
                rotation: [yaw, pitch],
                ..Default::default()
            },
            mode,
            length,
            read?,
            visit?,
            initialize?,
            edits?,
        )
    })
}
