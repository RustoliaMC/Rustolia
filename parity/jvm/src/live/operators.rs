//! ServerOpList membership is distinct from a positive permission level.
//! The task scheduler and the command dispatcher read the same table.
use super::{ffi, live_access};
use std::cell::RefCell;

// SAFETY: The caller supplies a login ID, the two UUID words and an action.
// No profile names or pointers cross into the grant operation.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_operator(id: i32, hi: i64, lo: i64, value: i32) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let Some(ops) = &live.operators else {
            // The unrestricted lab deliberately has no operator table.
            return Some(if value <= 0 { 0 } else { -2 });
        };
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&hi.to_be_bytes());
        uuid[8..].copy_from_slice(&lo.to_be_bytes());
        match value {
            -1 => Some(i32::from(ops.level(uuid).is_some())),
            0 | 1 => ops
                .set_player(&live.players, id, uuid, value == 1)
                .ok()
                .map(i32::from),
            _ => None,
        }
    })
}

thread_local! {
    static LIST: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// SAFETY: Each thread captures UUID/name pairs for one getOperators() call.
// Subsequent reads use scalar words and release the snapshot at the last.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_operators(offset: i32) -> i64 {
    std::panic::catch_unwind(|| {
        if offset < 0 {
            let mut bytes = Vec::new();
            if let Some(ops) = &live_access()?.operators {
                for (uuid, name) in ops.profiles() {
                    bytes.extend(uuid);
                    bytes.extend(i32::try_from(name.len()).ok()?.to_be_bytes());
                    bytes.extend(name.as_bytes());
                }
            }
            let length = i32::try_from(bytes.len()).ok()?;
            LIST.set(bytes);
            return Some(i64::from(length));
        }
        LIST.with_borrow_mut(|bytes| {
            let remaining = bytes.get(offset as usize..)?;
            let count = remaining.len().min(8);
            let mut word = [0; 8];
            word[..count].copy_from_slice(&remaining[..count]);
            if count == remaining.len() {
                *bytes = Vec::new();
            }
            Some(i64::from_be_bytes(word))
        })
    })
    .ok()
    .flatten()
    .unwrap_or(-1)
}
