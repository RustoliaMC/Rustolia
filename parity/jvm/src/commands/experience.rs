//! Detached orb snapshots. Send only named fields used by the API,
//! excluding unrecognized plugin metadata from the bounded exchange.
use super::*;
use rustolia::experience::Orb;
use rustolia::nbt::{Compound, Tag, write_network};

pub(crate) fn encode(orb: &Orb, input: i32) -> Option<Vec<u8>> {
    let saved = orb.snapshot_nbt().ok()?;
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
    let mut reply = messages.pop().and_then(|response| {
        let live = crate::plugins::live_access()?;
        decode_reply(&response, kind, &live.registry)
    }).unwrap_or(ControlReply { cancelled: true, ..Default::default() });
    reply.messages = messages;
    reply
}

fn decode_reply(
    response: &str,
    kind: i32,
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<ControlReply> {
    let mut fields = response.split_ascii_whitespace();
    let cancelled = match (kind, fields.next()?) {
        (21, "cooldown") | (22, "experience") | (23, "repair") => false,
        (21, "pickup_cancel") | (23, "repair_cancel") => true,
        _ => return None,
    };
    let experience = if cancelled { None } else { Some(fields.next()?.parse().ok()?) };
    let orb_reward = Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?));
    let mend_item = if kind == 23 && let Some(hex) = fields.next() {
        let bytes = super::decode_hex_bounded(hex, 256 * 1024)?;
        Some(rustolia::menu::read_plugin_stacks(&bytes, 1, registry).ok()?.pop()?)
    } else {
        None
    };
    if fields.next().is_some() {
        return None;
    }
    Some(ControlReply { cancelled, experience, orb_reward, mend_item, ..Default::default() })
}

#[test]
fn experience_reply_keeps_orb_mutations_and_mending_cancellation_independent() -> std::io::Result<()> {
    let registry = rustolia::registry::RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    let pickup = decode_reply("cooldown 4 12 3", 21, &registry).unwrap();
    assert_eq!((pickup.experience, pickup.orb_reward), (Some(4), Some((12, 3))));
    let mend = decode_reply("repair 8 15 2 0100", 23, &registry).unwrap();
    assert!(!mend.cancelled);
    assert_eq!((mend.experience, mend.orb_reward, mend.mend_item), (Some(8), Some((15, 2)), Some(None)));
    let veto = decode_reply("repair_cancel 15 2 0100", 23, &registry).unwrap();
    assert!(veto.cancelled);
    assert_eq!((veto.experience, veto.orb_reward, veto.mend_item), (None, Some((15, 2)), Some(None)));
    Ok(())
}
