//! Bukkit hanging event payloads.

use super::{Event, EventKind, EventPayload, Handle};

event!(HangingEvent, async = sync, cancel = none, {
    hanging: Handle,
});
impl HangingEvent {
    pub fn new(painting: Handle) -> Self {
        Self { hanging: painting }
    }
    pub fn entity(&self) -> Handle {
        self.hanging
    }
}
