use super::live_access;
use crate::commands::{Dispatch, exchange_bytes};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> rustolia::play::StatisticEvents {
    Arc::new(move |id, kind, key, old, new| {
        let Some(live) = live_access() else {
            return false;
        };
        let Ok(length) = u8::try_from(kind.len()) else {
            return false;
        };
        if !live.players.owns_entity(id) || key.len() + kind.len() > 1015 {
            return false;
        }
        let mut data = vec![length];
        data.extend(old.to_be_bytes());
        data.extend(new.to_be_bytes());
        data.extend(kind.as_bytes());
        data.extend(key.as_bytes());
        let Some(mut lines) = exchange_bytes(callback, id, 144, data) else {
            return false;
        };
        let allowed = lines.pop().as_deref() == Some("allow");
        if !lines.is_empty() {
            live.players.plugin_messages(id, lines);
        }
        allowed
    })
}

// SAFETY: This crate owns the exported symbol. Only primitive values cross
// the FFM boundary. Every possible Java int fits alongside our long sentinel.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_statistic(id: i32, kind: i32, value: i32, set: i32) -> i64 {
    std::panic::catch_unwind(|| {
        let live = live_access()?;
        let set = (set != -1).then_some(set);
        live.players.player_statistic(
            &live.registry,
            id,
            kind.try_into().ok()?,
            value.try_into().ok()?,
            set,
        )
    })
    .ok()
    .flatten()
    .map_or(i64::MIN, i64::from)
}
