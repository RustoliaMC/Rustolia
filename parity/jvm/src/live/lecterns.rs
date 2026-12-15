//! Owner-only lectern events. Inventory actions carry the existing stack
//! and page. Insertion carries the detached single-book proposal instead.
use super::{Frame, LiveAccess, live_access};
use crate::commands::{Dispatch, decode_hex};
use rustolia::play::{LecternEvent, LecternEvents, LecternInsertEvents};
use rustolia::player_data::Item;
use rustolia::{books, menu};
use std::sync::Arc;

pub(super) fn buttons(callback: Dispatch) -> LecternEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        match event.button {
            1 | 2 => {
                let reply = dispatch(&live, callback, &event, 47)?;
                let page = reply.strip_prefix("page ")?.parse::<i32>().ok()?;
                (reply == format!("page {page}")).then_some(page)
            }
            3 => (dispatch(&live, callback, &event, 46)? == "allow").then_some(event.page),
            _ => None,
        }
    })
}

pub(super) fn insertion(callback: Dispatch) -> LecternInsertEvents {
    Arc::new(move |event| {
        if event.button != 0 || event.page != 0 || event.book.count != 1 {
            return None;
        }
        let live = live_access()?;
        let reply = dispatch(&live, callback, &event, 48)?;
        if reply == "allow" {
            return Some(event.book);
        }
        let (kind, encoded) = reply.split_once(' ')?;
        let id = match kind {
            "writable" => books::WRITABLE,
            "written" => books::WRITTEN,
            _ => return None,
        };
        let mut book = Item::new(id, 1).ok()?;
        if !menu::read_patch(&decode_hex(encoded)?, &live.registry, &mut book).ok()?
            || (book.writable_book().is_none() && book.written_book().is_none())
        {
            return None;
        }
        Some(book)
    })
}

fn dispatch(
    live: &LiveAccess,
    callback: Dispatch,
    event: &LecternEvent,
    action: i32,
) -> Option<String> {
    let (sender, frame) = Frame::player(live, event.uuid, &event.owner, event.chunk.clone())?;
    if !frame.captures(event.pos) {
        return None;
    }
    let [x, y, z] = event.pos;
    let current = event.chunk.lectern(x, y, z, &live.registry).ok()?;
    if event.button == 0 {
        if current.book.is_some() {
            return None;
        }
    } else if current.page != event.page || current.book.as_ref() != Some(&event.book) {
        return None;
    }
    let mut input = Vec::new();
    for axis in event.pos {
        input.extend(axis.to_be_bytes());
    }
    input.push(u8::try_from(event.button).ok()?);
    input.extend(event.page.to_be_bytes());
    menu::write_stack(&mut input, &live.registry, Some(&event.book)).ok()?;
    frame.event_reply(&live.players, callback, sender, action, input)
}
