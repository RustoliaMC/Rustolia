use super::live_access;
use crate::commands::{Dispatch, decode_hex, exchange_bytes};
use rustolia::nbt::{Tag, read_network};
use rustolia::play::{AdvancementDecision as Decision, AdvancementEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> AdvancementEvents {
    Arc::new(move |id, key, criterion| {
        let Some(live) = live_access() else {
            return Decision::Cancel;
        };
        if !live.players.owns_entity(id) || key.len() + criterion.map_or(0, str::len) > 8189 {
            return Decision::Cancel;
        }
        let mut input = vec![u8::from(criterion.is_none())];
        input.extend((key.len() as u16).to_be_bytes());
        input.extend(key.as_bytes());
        if let Some(name) = criterion {
            input.extend(name.as_bytes());
        }
        let Some(mut lines) = exchange_bytes(callback, id, 158, input) else {
            return Decision::Cancel;
        };
        let decision = lines.pop().unwrap_or_default();
        if !lines.is_empty() {
            live.players.plugin_messages(id, lines);
        }
        if decision == "default" {
            return Decision::Default;
        }
        if criterion.is_none()
            && let Some(raw) = decision.strip_prefix("message ").and_then(decode_hex)
            && matches!(
                read_network(&raw, Default::default()),
                Ok(Tag::String(_) | Tag::Compound(_) | Tag::List(_))
            )
        {
            return Decision::Message(raw);
        }
        Decision::Cancel
    })
}
