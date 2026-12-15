//! A disconnect request can be made from any thread. The connection
//! dispatches the actual kick on the player owner before sending packet 32.
use super::{ControlReply, Dispatch, exchange_bytes, ffi};
use crate::components::Transfer;
use crate::plugins::live_access;
use rustolia::nbt::{Tag, read_network};
use std::cell::RefCell;

const LIMIT: usize = 256 * 1024;

thread_local! {
    static COMPONENT: Transfer = const { Transfer::new() };
    static REPLY: RefCell<Option<(i32, Vec<u8>)>> = const { RefCell::new(None) };
}

pub(super) fn kick(
    dispatch: Dispatch,
    id: i32,
    reason: Vec<u8>,
    cause: String,
) -> Option<ControlReply> {
    let mut packet = vec![u8::try_from(cause.len()).ok()?];
    packet.extend(cause.as_bytes());
    packet.extend(reason);
    REPLY.set(None);
    let lines = exchange_bytes(dispatch, id, 220, packet);
    let edited = REPLY.take();
    let mut messages = lines?;
    let result = messages.pop()?;
    let mut reply = ControlReply {
        messages,
        ..Default::default()
    };
    match result.as_str() {
        "cancel" => reply.cancelled = true,
        "allow" => {}
        "reason" => {
            let (actor, bytes) = edited?;
            if actor != id {
                return None;
            }
            reply.kick_reason = Some(bytes);
        }
        _ => return None,
    }
    Some(reply)
}

// SAFETY: A scalar-only transfer. Each zero-length word commits one
// complete, bounded component. There is no retained pointer into Java.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_disconnect(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        if !(0..=2).contains(&mode) {
            return None;
        }
        let bytes = COMPONENT.with(|input| input.accept(id, mode, offset, word, count, LIMIT))?;
        let Some(bytes) = bytes else { return Some(1) };
        let (cause, bytes) = if mode == 0 {
            let n = usize::from(*bytes.first()?);
            let cause = std::str::from_utf8(bytes.get(1..1 + n)?).ok()?;
            if cause.is_empty() || !cause.bytes().all(|b| b == b'_' || b.is_ascii_uppercase()) {
                return None;
            }
            (cause.to_owned(), bytes.get(1 + n..)?.to_vec())
        } else {
            (String::new(), bytes)
        };
        match read_network(&bytes, Default::default()).ok()? {
            Tag::String(_) | Tag::Compound(_) | Tag::List(_) => {}
            _ => return None,
        }
        match mode {
            0 => {
                return Some(i32::from(
                    live_access()?.players.request_kick(id, bytes, cause),
                ));
            }
            1 => REPLY.set(Some((id, bytes))),
            2 => live_access()?.players.announce_leave(id, bytes),
            _ => return None,
        }
        Some(1)
    })
}
