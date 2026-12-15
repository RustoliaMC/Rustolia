//! Detached orb snapshots. Send only named fields used by the API,
//! excluding unrecognized plugin metadata from the bounded exchange.
use super::*;
use rustolia::experience::Orb;
use rustolia::nbt::{Compound, Tag, write_network};

pub(crate) fn encode(orb: &Orb, input: i32) -> Option<Vec<u8>> {
    let saved = orb.to_nbt().ok()?;
    let mut data = Compound::new();
    for key in ["UUID", "Pos", "Value", "Count"] {
        data.insert(key, saved.get(key)?.clone());
    }
    let mut paper = Compound::new();
    if let Some(Tag::Compound(info)) = saved.get("Paper.ExpData") {
        for key in ["reason", "trigger", "source"] {
            if let Some(value) = info.get(key) {
                paper.insert(key, value.clone());
            }
        }
    }
    data.insert("Paper.ExpData", Tag::Compound(paper));
    let mut payload = orb.id().to_be_bytes().to_vec();
    payload.extend(input.to_be_bytes());
    payload.extend(write_network(&Tag::Compound(data)).ok()?);
    Some(payload)
}

pub(super) fn send(dispatch: Dispatch, id: i32, kind: i32, orb: &Orb, input: i32) -> ControlReply {
    request(dispatch, id, kind, encode(orb, input))
}

pub(super) fn mend(
    dispatch: Dispatch,
    id: i32,
    orb: &Orb,
    slot: usize,
    item: &rustolia::player_data::Item,
    repair: i32,
    cost: i32,
) -> ControlReply {
    let payload = encode(orb, repair).and_then(|mut bytes| {
        bytes.push(u8::try_from(slot).ok()?);
        bytes.extend(cost.to_be_bytes());
        let live = crate::plugins::live_access()?;
        rustolia::menu::write_stack(&mut bytes, &live.registry, Some(item)).ok()?;
        Some(bytes)
    });
    request(dispatch, id, 23, payload)
}

fn request(dispatch: Dispatch, id: i32, kind: i32, payload: Option<Vec<u8>>) -> ControlReply {
    let mut messages = payload
        .and_then(|data| exchange_bytes(dispatch, id, kind, data))
        .unwrap_or_default();
    let experience = messages.pop().and_then(|response| {
        response
            .strip_prefix(match kind {
                21 => "cooldown ",
                22 => "experience ",
                23 => "repair ",
                _ => return None,
            })?
            .parse()
            .ok()
    });
    ControlReply {
        cancelled: experience.is_none(),
        experience,
        messages,
        ..Default::default()
    }
}
