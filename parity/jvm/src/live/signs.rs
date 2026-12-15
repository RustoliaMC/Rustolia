//! Four literal lines, length-prefixed so empty lines and arbitrary UTF-8
//! survive the one-response command bridge without a delimiter convention.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{ControlReply, SignChangeEvent, SignChangeEvents};
use std::sync::Arc;

const MAX_LINE: usize = 384;

pub(super) fn provider(callback: Dispatch) -> SignChangeEvents {
    Arc::new(move |event| dispatch(event, callback))
}

/// UncheckedSignChangeEvent runs on the player owner. There may be no
/// real sign here, so no target block snapshot or owner query is needed.
pub(crate) fn unchecked(
    callback: Dispatch,
    sender: i32,
    pos: [i32; 3],
    front: bool,
    lines: &[String; 4],
) -> ControlReply {
    let mut messages = encode(pos, front, lines)
        .and_then(|input| crate::commands::exchange_bytes(callback, sender, 45, input))
        .unwrap_or_default();
    ControlReply {
        cancelled: messages.pop().as_deref() != Some("allow"),
        messages,
        ..Default::default()
    }
}

fn dispatch(event: SignChangeEvent, callback: Dispatch) -> Option<[String; 4]> {
    let live = live_access()?;
    let (sender, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk.clone())?;
    if !frame.captures(event.pos) {
        return None;
    }
    let input = encode(event.pos, event.front, &event.lines)?;
    let reply = frame.event_reply(&live.players, callback, sender, 44, input)?;
    if reply == "allow" {
        return Some(event.lines);
    }
    edited(&reply)
}

fn encode(pos: [i32; 3], front: bool, lines: &[String; 4]) -> Option<Vec<u8>> {
    let mut input = Vec::new();
    for axis in pos {
        input.extend(axis.to_be_bytes());
    }
    input.push(u8::from(front));
    for line in lines {
        if line.encode_utf16().count() > MAX_LINE {
            return None;
        }
        input.extend(u16::try_from(line.len()).ok()?.to_be_bytes());
        input.extend(line.as_bytes());
    }
    Some(input)
}

fn edited(reply: &str) -> Option<[String; 4]> {
    let mut input = reply.strip_prefix("edit ")?;
    let mut lines = [const { String::new() }; 4];
    for line in &mut lines {
        let (length, data) = input.split_once(':')?;
        if length.len() > 4 || !length.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (text, rest) = data.split_at_checked(length.parse().ok()?)?;
        if text.encode_utf16().count() > MAX_LINE {
            return None;
        }
        *line = text.to_owned();
        input = rest;
    }
    input.is_empty().then_some(lines)
}

#[test]
fn sign_edits_require_four_complete_literal_lines() {
    assert_eq!(
        edited("edit 4:🍏0:3:a:b1: ").unwrap(),
        ["🍏", "", "a:b", " "]
    );
    for bad in [
        "cancel",
        "edit 1:🍏0:0:0:",
        "edit 0:0:0:",
        "edit 0:0:0:0:x",
        "edit +0:0:0:0:",
    ] {
        assert!(edited(bad).is_none());
    }
    assert!(edited(&format!("edit 0:0:0:385:{}", "x".repeat(385))).is_none());
}
