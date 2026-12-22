//! Four literal lines, length-prefixed so empty lines and arbitrary UTF-8
//! survive the one-response command bridge without a delimiter convention.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::{
    chat::ComponentSerialization,
    nbt::Tag,
    play::{ControlReply, SignChangeEvent, SignChangeEvents},
};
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

fn dispatch(event: SignChangeEvent, callback: Dispatch) -> Option<[Option<Tag>; 4]> {
    let live = live_access()?;
    let (sender, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk.clone())?;
    if !frame.captures(event.pos) {
        return None;
    }
    let input = encode(event.pos, event.front, &event.lines)?;
    let reply = frame.event_reply(&live.players, callback, sender, 44, input)?;
    if reply == "allow" {
        return Some(Default::default());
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

fn edited(reply: &str) -> Option<[Option<Tag>; 4]> {
    let mut fields = reply.strip_prefix("edit ")?.split(' ');
    let mut lines = [const { None }; 4];
    for line in &mut lines {
        let field = fields.next()?;
        if field != "-" {
            let bytes = crate::commands::decode_hex(field)?;
            let tag = rustolia::nbt::read_network(&bytes, Default::default()).ok()?;
            ComponentSerialization::from_nbt(&tag).ok()?;
            *line = Some(tag);
        }
    }
    fields.next().is_none().then_some(lines)
}

#[test]
fn sign_edits_carry_components_and_leave_other_lines_untouched() {
    let expected = ComponentSerialization::from_json(&serde_json::json!({
        "translate": "block.minecraft.oak_sign",
        "color": "gold",
        "extra": [{"text": "!", "bold": true}]
    }))
    .unwrap();
    let tag = ComponentSerialization::to_nbt(&expected).unwrap();
    let hex: String = rustolia::nbt::write_network(&tag)
        .unwrap()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        edited(&format!("edit - {hex} - -")).unwrap(),
        [None, Some(tag), None, None]
    );
    for bad in [
        "cancel",
        "edit - - -",
        "edit - - - - -",
        "edit 0300000000 - - -",
    ] {
        assert!(edited(bad).is_none(), "{bad}");
    }
}
