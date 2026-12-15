//! Bounded, thread-local transfers of encoded Adventure components.
//! A zero-length word commits a complete payload, including an empty
//! payload for clearing an optional component.
use std::cell::RefCell;

pub(crate) struct Transfer(RefCell<(i32, i32, Vec<u8>)>);

impl Transfer {
    pub(crate) const fn new() -> Self {
        Self(RefCell::new((0, 0, Vec::new())))
    }

    pub(crate) fn accept(
        &self,
        id: i32,
        mode: i32,
        offset: i32,
        word: i64,
        count: i32,
        limit: usize,
    ) -> Option<Option<Vec<u8>>> {
        let offset = usize::try_from(offset).ok()?;
        let count = usize::try_from(count).ok()?;
        if count > 8 || offset + count > limit {
            return None;
        }
        let mut state = self.0.borrow_mut();
        if offset == 0 {
            *state = (id, mode, Vec::new());
        }
        let (actor, kind, bytes) = &mut *state;
        if id != *actor || mode != *kind || bytes.len() != offset {
            return None;
        }
        bytes.extend_from_slice(&word.to_be_bytes()[..count]);
        Some((count == 0).then(|| std::mem::take(bytes)))
    }
}
