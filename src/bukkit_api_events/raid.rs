//! Bukkit raid event payloads.

use super::{Event, EventKind, EventPayload, Handle};

event!(RaidEvent: super::world::WorldEvent, async = base, cancel = none, {
    raid: Handle,
});
impl RaidEvent {
    pub fn new(raid: Handle, world: Handle) -> Self {
        Self {
            base: super::world::WorldEvent::new(world),
            raid,
        }
    }
    pub fn raid(&self) -> Handle {
        self.raid
    }
}
