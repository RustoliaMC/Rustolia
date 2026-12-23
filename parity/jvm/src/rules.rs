//! Game rule IDs are local indices verified against the pinned Java registry
//! by key. Use i64::MIN for cancellation or unavailable data, leaving the
//! entire signed i32 range (including valid negative rule values) intact.
use crate::plugins::{ffi, live_access};
use rustolia::gamerules::{Rule, Value};
use rustolia::play::{DifficultyEvents, DimensionRuleEvents, GameRuleAccess, LocalServer};
use std::sync::Arc;

pub(super) type Dispatch = extern "C" fn(sender: i32, index: i32, value: i32) -> i64;
pub(super) type DifficultyDispatch =
    extern "C" fn(dimension: i32, sender: i32, old: i32, requested: i32);

// The global owner notifies listeners before applying the requested level.
// This Paper event has neither a cancellation flag nor a replacement value.
pub(super) fn difficulty_provider(dispatch: DifficultyDispatch) -> DifficultyEvents {
    Arc::new(move |dimension, sender, old, requested| {
        dispatch(
            crate::live::dimensions::code(dimension).into(),
            sender.unwrap_or(-1),
            old as i32,
            requested as i32,
        );
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_difficulty(dimension: i32) -> i32 {
    ffi(|| {
        let live = live_access()?;
        live.dimension(dimension)?;
        Some(live.rules.get(dimension as usize)?.as_ref()?.difficulty()? as i32)
    })
}

// One signed amount or a cancellation marker. A text reply preserves
// the full Java long range, including i64::MIN.
pub(super) fn night_skip(
    dispatch: crate::commands::Dispatch,
) -> rustolia::play::ClockTimeSkipEvents {
    Arc::new(move |now, amount| {
        let input = [now.to_be_bytes(), amount.to_be_bytes()].concat();
        let values = crate::commands::exchange_bytes(dispatch, -1, 42, input)?;
        match values.as_slice() {
            [value] if value != "cancel" => value.parse().ok(),
            _ => None,
        }
    })
}

pub(super) fn weather(dispatch: crate::commands::Dispatch) -> rustolia::play::WeatherEvents {
    use rustolia::play::WeatherCause;
    Arc::new(move |dimension, cause, thunder, enabled| {
        let input = vec![
            crate::live::dimensions::code(dimension),
            match cause {
                WeatherCause::Natural => 0,
                WeatherCause::Command => 1,
                WeatherCause::Sleep => 2,
            },
            u8::from(thunder),
            u8::from(enabled),
        ];
        crate::commands::exchange_bytes(dispatch, -1, 213, input)
            .is_some_and(|reply| matches!(reply.as_slice(), [value] if value == "allow"))
    })
}

fn convert(rule: Rule, encoded: i32) -> Option<Value> {
    let value = match (rule.bounds(), encoded) {
        (None, 0 | 1) => Value::Bool(encoded == 1),
        (Some(_), _) => Value::Int(encoded),
        _ => return None,
    };
    rule.accepts(value).then_some(value)
}

pub(super) fn mounts(server: &LocalServer) -> [Option<GameRuleAccess>; 3] {
    let mut rules = [None, None, None];
    for &world in server.dimensions() {
        rules[usize::from(crate::live::dimensions::code(world))] =
            server.game_rule_access_for(world);
    }
    rules
}

// The low 16 bits remain the Java-verified registry index. The upper
// bits select a mounted level, including for a sender-less API write.
pub(super) fn provider(dispatch: Dispatch) -> DimensionRuleEvents {
    Arc::new(move |world| {
        let high = i32::from(crate::live::dimensions::code(world)) << 16;
        Arc::new(move |sender, rule, value| {
            let index = Rule::ALL.iter().position(|&item| item == rule)?;
            let result = dispatch(
                sender.unwrap_or(-1),
                high | index as i32,
                value.command_result(),
            );
            convert(rule, i32::try_from(result).ok()?)
        })
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_rule_key(index: i32, offset: i32) -> i64 {
    let Some(data) = Rule::ALL
        .get(index as usize)
        .and_then(|rule| rule.id().as_bytes().get(offset as usize..))
    else {
        return 0;
    };
    let mut word = [0; 8];
    let len = data.len().min(word.len());
    word[..len].copy_from_slice(&data[..len]);
    i64::from_be_bytes(word)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_rule_read(index: i32) -> i64 {
    std::panic::catch_unwind(|| {
        let rule = *Rule::ALL.get((index & 0xffff) as usize)?;
        let live = live_access()?;
        live.dimension(index >> 16)?;
        let value = live
            .rules
            .get((index >> 16) as usize)?
            .as_ref()?
            .read()?
            .get(rule);
        Some(i64::from(value.command_result()))
    })
    .ok()
    .flatten()
    .unwrap_or(i64::MIN)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_rule_set(index: i32, value: i32) -> i32 {
    ffi(|| {
        let rule = *Rule::ALL.get((index & 0xffff) as usize)?;
        let value = convert(rule, value)?;
        let live = live_access()?;
        live.dimension(index >> 16)?;
        Some(i32::from(
            live.rules
                .get((index >> 16) as usize)?
                .as_ref()?
                .set(rule, value)
                .ok()?,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustolia::level::BuiltinDimension::{End, Nether};
    use rustolia::properties::Difficulty::{Easy, Hard, Normal, Peaceful};
    use std::cell::RefCell;

    #[test]
    fn difficulty_dispatch_preserves_world_sender_and_both_values() {
        thread_local! {
            static CHANGES: RefCell<Vec<[i32; 4]>> = const { RefCell::new(Vec::new()) };
        }
        extern "C" fn record(dimension: i32, sender: i32, old: i32, requested: i32) {
            CHANGES.with_borrow_mut(|changes| changes.push([dimension, sender, old, requested]));
        }
        let notify = difficulty_provider(record);
        notify(Nether, Some(32), Normal, Hard);
        notify(End, None, Easy, Peaceful);
        CHANGES
            .with_borrow(|changes| assert_eq!(changes.as_slice(), [[1, 32, 2, 3], [2, -1, 1, 0]]));
    }
}
