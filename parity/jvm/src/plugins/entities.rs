//! Bind the Java scheduler once to a login's queue. A retained scheduler
//! cannot start operating on a new connection with the same profile UUID.

use super::{Owner, SESSION, Storage, ffi};
use rustolia::scheduler::ScheduleError;

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_entity(hi: i64, lo: i64) -> i32 {
    ffi(|| {
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&hi.to_be_bytes());
        uuid[8..].copy_from_slice(&lo.to_be_bytes());
        let mut slot = SESSION.lock().ok()?;
        let session = slot.as_mut()?;
        let Storage::Live(access) = &session.storage else {
            return None;
        };
        let entity = access.players.get(uuid)?;
        let id = i32::try_from(entity.id()).ok()?;
        session.entities.entry(id).or_insert(entity);
        Some(id)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_owns_entity(entity: i32) -> i32 {
    ffi(|| {
        let (players, handle) = {
            let slot = SESSION.lock().ok()?;
            let session = slot.as_ref()?;
            let handle = session.entities.get(&entity)?.clone();
            let Storage::Live(access) = &session.storage else {
                return None;
            };
            (access.players.clone(), handle)
        };
        Some(i32::from(
            handle.owns_retirement() || players.owns_entity(entity),
        ))
    })
}

/// Entity ticks are positive. A negative tick signals terminal retirement
/// on the last owner and never runs the normal Java callback.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_schedule_entity(
    id: i64,
    entity: i32,
    delay: i64,
    period: i64,
) -> i32 {
    ffi(|| {
        let mut slot = SESSION.lock().ok()?;
        let session = slot.as_mut()?;
        if id <= 0 || session.handles.contains_key(&id) {
            return None;
        }
        let visit = session.visit;
        let Some(handle) = session.entities.get(&entity) else {
            // A plugin can retain a retired entity's scheduler indefinitely.
            return Some(1);
        };
        match handle.add(
            delay,
            (period != 0).then_some(period),
            move |_, tick| visit(id, tick.number),
            Some(Box::new(move || visit(id, -1))),
        ) {
            Ok(task) => {
                session.handles.insert(id, (Owner::Entity(entity), task));
                Some(0)
            }
            Err(ScheduleError::Stopped) => Some(1),
            Err(_) => None,
        }
    })
}

/// Keep ownership valid through any still-running retirement callbacks.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_collect_entity(entity: i32) -> i32 {
    ffi(|| {
        let mut slot = SESSION.lock().ok()?;
        let session = slot.as_mut()?;
        if !session.entities.get(&entity)?.is_retired()
            || session
                .handles
                .values()
                .any(|(owner, _)| matches!(owner, Owner::Entity(found) if *found == entity))
        {
            return Some(0);
        }
        session.entities.remove(&entity);
        Some(1)
    })
}
