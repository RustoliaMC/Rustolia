//! Login-specific calls made by plugins outside the synchronous command
//! exchange. Messages use the same bounded UTF-8 lines as owner replies.
use super::ffi;
use std::cell::RefCell;

thread_local! {
    static MESSAGE: RefCell<(i32, Vec<u8>)> = const { RefCell::new((0, Vec::new())) };
}

// SAFETY: this library owns the symbol and receives scalar UTF-8 fragments.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_message(id: i32, offset: i32, word: i64, size: i32) -> i32 {
    ffi(|| {
        let offset = usize::try_from(offset).ok()?;
        let bytes = word.to_be_bytes();
        let fragment = bytes.get(..usize::try_from(size).ok()?)?;
        if id <= 0 || offset + fragment.len() > 8192 {
            return None;
        }
        let message = MESSAGE.with_borrow_mut(|(recipient, input)| {
            if offset == 0 {
                *recipient = id;
                input.clear();
            }
            if *recipient != id || input.len() != offset {
                return None;
            }
            if size == 0 {
                let text = String::from_utf8(std::mem::take(input)).ok()?;
                return Some(Some(text));
            }
            input.extend(fragment);
            Some(None)
        })?;
        if let Some(text) = message {
            crate::plugins::live_access()?
                .players
                .plugin_messages(id, vec![text]);
        }
        Some(1)
    })
}

// SAFETY: The error sentinel is outside both the i32 and u32 range.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_living(id: i32, field: i32) -> i64 {
    std::panic::catch_unwind(|| {
        let state = crate::plugins::live_access()?.players.living_state(id)?;
        Some(match field {
            0 => i64::from(state.living) | (i64::from(state.riding) << 8),
            1 => i64::from(state.arrows),
            2 => i64::from(state.stingers),
            3 => i64::from(state.absorption.to_bits()),
            _ => return None,
        })
    })
    .ok()
    .flatten()
    .unwrap_or(i64::MIN)
}
