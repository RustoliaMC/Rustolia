//! Login-specific tab list and visibility changes. Java owns the plugin
//! reference sets, Rust owns the effective per-viewer visibility.
use super::{ffi, live_access};
use crate::components::Transfer;

// SAFETY: The caller can supply only login IDs, a selector and a scalar value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_visibility(viewer: i32, target: i32, kind: i32, value: i32) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let players = &live.players;
        let success = match kind {
            0 => players.can_see(viewer, target),
            1 => players.visible_by_default(target),
            2 => players.set_visible_by_default(target, value != 0),
            3 => players.set_visibility_inverted(viewer, target, value != 0),
            4 => players.is_listed(viewer, target),
            5 => players.set_listed(viewer, target, value != 0),
            6 => players.set_list_order(target, value),
            _ => return None,
        };
        Some(i32::from(success))
    })
}

// SAFETY: This call takes only scalar ids and UUID halves. Reading an
// observer's pairings neither acquires a region nor enters the JVM.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_tracked_by(viewer: i32, id: i32, high: i64, low: i64) -> i32 {
    ffi(|| {
        if viewer <= 0 || id <= 0 || viewer == id {
            return None;
        }
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&high.to_be_bytes());
        uuid[8..].copy_from_slice(&low.to_be_bytes());
        Some(i32::from(live_access()?.players.tracks(viewer, id, uuid)))
    })
}

// SAFETY: UUID halves and the viewer's current login id are copied by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_mob_visibility(
    viewer: i32,
    high: i64,
    low: i64,
    visible: i32,
) -> i32 {
    ffi(|| {
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&high.to_be_bytes());
        uuid[8..].copy_from_slice(&low.to_be_bytes());
        let live = live_access()?;
        Some(i32::from(live.players.set_mob_visibility(
            viewer,
            uuid,
            visible != 0,
        )))
    })
}

thread_local! {
    static COMPONENT: Transfer = const { Transfer::new() };
}

// SAFETY: Each call copies at most one scalar word. PlayerEntities validates
// both the component count and the complete network NBT before publication.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_list_component(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        let bytes =
            COMPONENT.with(|input| input.accept(id, mode, offset, word, count, 1024 * 1024))?;
        let Some(bytes) = bytes else { return Some(1) };
        let live = live_access()?;
        let success = match mode {
            0 => live
                .players
                .set_list_name(id, (!bytes.is_empty()).then_some(bytes)),
            1 => live.players.set_list_header(id, bytes),
            _ => return None,
        };
        Some(i32::from(success))
    })
}
