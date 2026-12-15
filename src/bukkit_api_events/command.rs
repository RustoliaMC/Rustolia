//! Bukkit command event payloads.

use super::{CommandSource, Component, Event, EventKind, EventPayload, Handle};

event!(UnknownCommandEvent, async = sync, cancel = none, {
    command_source: CommandSource,
    command_line: String,
    message: Option<Component>,
});
impl UnknownCommandEvent {
    pub fn new(
        command_source: CommandSource,
        command_line: String,
        message: Option<Component>,
    ) -> Self {
        Self {
            command_source,
            command_line,
            message,
        }
    }
    pub fn command_source(&self) -> &CommandSource {
        &self.command_source
    }
    pub fn command_line(&self) -> &str {
        &self.command_line
    }
    pub fn message(&self) -> Option<&Component> {
        self.message.as_ref()
    }
    pub fn set_message(&mut self, value: Option<Component>) {
        self.message = value;
    }
    pub fn sender(&self) -> Handle {
        self.command_source.sender
    }
}
