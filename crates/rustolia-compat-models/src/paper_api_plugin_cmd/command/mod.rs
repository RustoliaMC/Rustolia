//! Brigadier command registration, typed arguments and host-side resolution.

mod arguments;
mod dispatcher;
mod resolvers;

pub use arguments::*;
pub use dispatcher::*;
pub use resolvers::*;

use super::{Component, Location};
use std::fmt;

fn brigadier_whitespace(ch: char) -> bool {
    matches!(ch, '\u{0009}'..='\u{000d}' | '\u{001c}'..='\u{0020}' | '\u{1680}'
        | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}'
        | '\u{205f}' | '\u{3000}')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSyntaxError {
    pub message: String,
    /// Byte offset in the UTF-8 command input, when known.
    pub cursor: Option<usize>,
}

impl CommandSyntaxError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cursor: None,
        }
    }

    pub fn at(mut self, cursor: usize) -> Self {
        self.cursor = Some(cursor);
        self
    }
}

impl fmt::Display for CommandSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.cursor {
            Some(cursor) => write!(f, "{} at byte {cursor}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for CommandSyntaxError {}

pub trait CommandSender {
    fn has_permission(&self, permission: &str) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Entity {
    pub id: u128,
    pub is_player: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Player(pub u128);

#[derive(Clone, Copy)]
pub enum Audience<'a> {
    Sender(&'a dyn CommandSender),
    Player(Player),
}

pub trait TagResolver {
    fn resolve(&self, tag: &str) -> Option<Component>;
}

pub trait CommandSourceStack {
    fn location(&self) -> &Location;
    fn sender(&self) -> &dyn CommandSender;
    fn executor(&self) -> Option<Entity>;
    fn with_location(&self, location: Location) -> Box<dyn CommandSourceStack + '_>;
    fn with_executor(&self, executor: Entity) -> Box<dyn CommandSourceStack + '_>;
    fn send_reply(&self, message: Component);
    fn send_success(&self, message: Component, allow_informing_admins: bool);
    fn send_failure(&self, message: Component);

    fn entity_or_error(&self) -> Result<Entity, CommandSyntaxError> {
        self.executor()
            .ok_or_else(|| CommandSyntaxError::new("This command requires an entity"))
    }

    fn player_or_error(&self) -> Result<Player, CommandSyntaxError> {
        self.executor()
            .filter(|entity| entity.is_player)
            .map(|entity| Player(entity.id))
            .ok_or_else(|| CommandSyntaxError::new("This command requires a player"))
    }

    fn deserialize_rich(
        &self,
        message: &str,
        audience: Audience<'_>,
        resolvers: &[&dyn TagResolver],
    ) -> Component;

    fn send_rich_reply(&self, message: &str, resolvers: &[&dyn TagResolver]) {
        let audience = self
            .player_or_error()
            .map_or_else(|_| Audience::Sender(self.sender()), Audience::Player);
        self.send_reply(self.deserialize_rich(message, audience, resolvers));
    }

    fn send_rich_success(&self, message: &str, resolvers: &[&dyn TagResolver]) {
        self.send_success_with_admins(self.deserialize_rich(
            message,
            Audience::Sender(self.sender()),
            resolvers,
        ));
    }

    fn send_success_with_admins(&self, message: Component) {
        self.send_success(message, true);
    }

    fn send_rich_failure(&self, message: &str, resolvers: &[&dyn TagResolver]) {
        self.send_failure(self.deserialize_rich(
            message,
            Audience::Sender(self.sender()),
            resolvers,
        ));
    }
}

pub trait CommandBlockHolder {
    fn command(&self) -> &str;
    fn set_command(&mut self, command: Option<String>);
    fn last_output(&self) -> Option<&Component>;
    fn set_last_output(&mut self, output: Option<Component>);
    fn success_count(&self) -> i32;
    fn set_success_count(&mut self, count: i32);
}

pub trait BasicCommand {
    fn execute(
        &self,
        source: &dyn CommandSourceStack,
        args: &[&str],
    ) -> Result<(), CommandSyntaxError>;

    fn suggest(&self, _source: &dyn CommandSourceStack, _args: &[&str]) -> Vec<String> {
        Vec::new()
    }

    fn permission(&self) -> Option<&str> {
        None
    }

    fn can_use(&self, sender: &dyn CommandSender) -> bool {
        self.permission()
            .is_none_or(|permission| sender.has_permission(permission))
    }
}

/// Adventure-to-Brigadier conversion supplied by the host.
pub trait MessageComponentSerializer {
    type Message;

    fn serialize(&self, component: &Component) -> Self::Message;
    fn deserialize(&self, message: &Self::Message) -> Component;
}
