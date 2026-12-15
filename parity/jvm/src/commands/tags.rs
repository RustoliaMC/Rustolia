//! Copy-on-write iteration uses one immutable snapshot even if the player
//! moves or changes tags during the plugin's iteration.
use super::ffi;
use std::cell::RefCell;

thread_local! {
    static SNAPSHOT: RefCell<(i32, Vec<u8>)> = const { RefCell::new((0, Vec::new())) };
    static NAME: RefCell<(i32, Vec<u8>)> = const { RefCell::new((0, Vec::new())) };
}

// SAFETY: This library owns the symbol. A negative offset captures a fresh
// snapshot and reports its byte length. Subsequent calls return scalar words.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_tags(id: i32, offset: i32) -> i64 {
    std::panic::catch_unwind(|| {
        if offset < 0 {
            let names = crate::plugins::live_access()?.players.scoreboard_tags(id)?;
            let mut bytes = Vec::new();
            for name in names {
                bytes.extend(u16::try_from(name.len()).ok()?.to_be_bytes());
                bytes.extend(name.as_bytes());
            }
            let length = i64::try_from(bytes.len()).ok()?;
            SNAPSHOT.set((id, bytes));
            return Some(length);
        }
        SNAPSHOT.with_borrow_mut(|(owner, bytes)| {
            if *owner != id {
                return None;
            }
            let mut result = [0; 8];
            let remaining = bytes.get(offset as usize..)?;
            let count = remaining.len().min(8);
            result[..count].copy_from_slice(&remaining[..count]);
            if count == remaining.len() {
                *bytes = Vec::new();
                *owner = 0;
            }
            Some(i64::from_be_bytes(result))
        })
    })
    .ok()
    .flatten()
    .unwrap_or(-1)
}

// SAFETY: UTF-8 bytes are packed in scalar words. The final zero-length
// fragment commits a single tag, with a second owner check on the Rust side.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_tag(
    id: i32,
    add: i32,
    offset: i32,
    word: i64,
    size: i32,
) -> i32 {
    ffi(|| {
        let offset = usize::try_from(offset).ok()?;
        let bytes = word.to_be_bytes();
        let fragment = bytes.get(..usize::try_from(size).ok()?)?;
        if id <= 0 || !(0..=1).contains(&add) || offset + fragment.len() > u16::MAX as usize {
            return None;
        }
        let name = NAME.with_borrow_mut(|(owner, input)| {
            if offset == 0 {
                *owner = id;
                input.clear();
            }
            if *owner != id || input.len() != offset {
                return None;
            }
            if fragment.is_empty() {
                *owner = 0;
                return Some(Some(String::from_utf8(std::mem::take(input)).ok()?));
            }
            input.extend(fragment);
            Some(None)
        })?;
        let Some(name) = name else {
            return Some(0);
        };
        let changed = crate::plugins::live_access()?
            .players
            .change_scoreboard_tag(id, &name, add == 1)?;
        Some(i32::from(changed))
    })
}
