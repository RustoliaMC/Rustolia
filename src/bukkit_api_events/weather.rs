//! Bukkit weather event payloads.

use super::{Event, EventKind, EventPayload, Handle};

event!(WeatherEvent, async = sync, cancel = none, {
    world: Handle,
});
impl WeatherEvent {
    pub fn new(world: Handle) -> Self {
        Self { world }
    }
    pub fn world(&self) -> Handle {
        self.world
    }
}
