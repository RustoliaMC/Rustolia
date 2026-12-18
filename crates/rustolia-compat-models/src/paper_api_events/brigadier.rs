//! Command graph and suggestion events.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StringRange {
    start: u32,
    end: u32,
}

impl StringRange {
    pub fn new(start: u32, end: u32) -> Result<Self, InvalidField> {
        if start > end {
            return Err(InvalidField {
                field: "range end",
                requirement: "at least the start",
            });
        }
        Ok(Self { start, end })
    }

    pub fn start(self) -> u32 {
        self.start
    }
    pub fn end(self) -> u32 {
        self.end
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub range: StringRange,
    pub text: String,
    pub tooltip: Option<Component>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestions {
    pub range: StringRange,
    pub entries: Vec<Suggestion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandNode {
    pub handle: Handle,
    pub name: String,
    pub children: Vec<CommandNode>,
}

payload! { AsyncPlayerSendCommandsEvent {
    player: Handle, command_node: CommandNode => set_command_node, has_fired_async: bool,
} }
payload! { AsyncPlayerSendSuggestionsEvent {
    player: Handle, suggestions: Suggestions => set_suggestions, buffer: String,
} }
payload! { CommandRegisteredEvent {
    command_label: String, command: Handle, brigadier_command: Handle,
    root: CommandNode => set_root, default_args: CommandNode => set_default_args,
    literal: CommandNode => set_literal,
} defaults { raw_command: bool => set_raw_command = false } }
