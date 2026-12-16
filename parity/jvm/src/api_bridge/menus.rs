//! Custom chest requests use the live player's mailbox. Menu callbacks
//! retain the host's session-scoped command stub until the connection ends.

use super::super::commands::{Dispatch, menu_exchange};
use crate::plugins::{ffi, live_access};
use rustolia::{menu, nbt};
use std::sync::Arc;

pub(crate) const LIMIT: usize = 256 * 1024;
pub(crate) type ReadWord = extern "C" fn(i32) -> i64;

/// The payload is a network NBT title followed by size-delimited stacks.
pub(crate) fn open(
    id: i32,
    token: i32,
    size: i32,
    length: i32,
    read: Option<ReadWord>,
    dispatch: Option<Dispatch>,
) -> i32 {
    ffi(|| {
        let size = usize::try_from(size).ok()?;
        let length = usize::try_from(length).ok()?;
        if id <= 0
            || token <= 0
            || !(9..=54).contains(&size)
            || !size.is_multiple_of(9)
            || !(size * 2 + 1..=LIMIT).contains(&length)
        {
            return None;
        }
        let (read, dispatch) = (read?, dispatch?);
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let mut payload = Vec::with_capacity(length);
        for offset in (0..length).step_by(8) {
            let word = read(offset as i32).to_be_bytes();
            payload.extend_from_slice(&word[..(length - offset).min(8)]);
        }
        let (title, offset) = nbt::read_network_prefix(&payload, nbt::Limits::default()).ok()?;
        let items = menu::read_plugin_stacks(&payload[offset..], size, &live.registry).ok()?;
        let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
        live.players
            .plugin_open_menu(id, token, title, items, callback)
            .map(i32::from)
    })
}

pub(crate) fn close(id: i32, token: i32) -> i32 {
    ffi(|| {
        if id <= 0 || token <= 0 {
            return None;
        }
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        live.players.plugin_close_menu(id, token).map(i32::from)
    })
}
