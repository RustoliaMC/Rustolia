//! Custom menu requests use the live player's mailbox. Menu callbacks
//! retain the host's session-scoped command stub until the connection ends.

use super::super::commands::{Dispatch, menu_exchange};
use crate::plugins::{ffi, live_access};
use rustolia::{menu, nbt};
use std::sync::Arc;

pub(crate) const LIMIT: usize = 256 * 1024;
pub(crate) type ReadWord = extern "C" fn(i32) -> i64;

pub(crate) fn decode_kind(kind: i32, size: usize) -> Option<menu::PluginMenuKind> {
    use menu::PluginMenuKind::{Chest, Grid, Hopper};

    match (kind, size) {
        (0, 9..=54) if size.is_multiple_of(9) => Some(Chest((size / 9) as u8)),
        (1, 5) => Some(Hopper),
        (2, 9) => Some(Grid),
        _ => None,
    }
}

fn read_payload(length: usize, read: ReadWord) -> Vec<u8> {
    let mut payload = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        payload.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    payload
}

/// The payload is a network NBT title followed by size-delimited stacks.
pub(crate) fn open(
    id: i32,
    token: i32,
    kind: i32,
    size: i32,
    length: i32,
    read: Option<ReadWord>,
    dispatch: Option<Dispatch>,
) -> i32 {
    ffi(|| {
        let size = usize::try_from(size).ok()?;
        let kind = decode_kind(kind, size)?;
        let length = usize::try_from(length).ok()?;
        if id <= 0 || token <= 0 || !(size * 2 + 1..=LIMIT).contains(&length) {
            return None;
        }
        let (read, dispatch) = (read?, dispatch?);
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        let (title, offset) = nbt::read_network_prefix(&payload, nbt::Limits::default()).ok()?;
        let items = menu::read_plugin_stacks(&payload[offset..], size, &live.registry).ok()?;
        let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
        live.players
            .plugin_open_menu(id, token, kind, title, items, callback)
            .map(i32::from)
    })
}

pub(crate) fn close(id: i32, token: i32) -> i32 {
    ffi(|| {
        if id <= 0 || token == 0 {
            return None;
        }
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        live.players.plugin_close_menu(id, token).map(i32::from)
    })
}

pub(crate) fn cursor(id: i32, token: i32, length: i32, read: Option<ReadWord>) -> i32 {
    ffi(|| {
        let length = usize::try_from(length).ok()?;
        if id <= 0 || token == 0 || !(2..=LIMIT).contains(&length) {
            return None;
        }
        let read = read?;
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        let cursor = menu::read_plugin_stacks(&payload, 1, &live.registry)
            .ok()?
            .pop()?;
        live.players
            .plugin_menu_cursor(id, token, cursor)
            .map(i32::from)
    })
}
