//! Command-source delegation across the host boundary.

use super::commands::CommandError;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SourceHandle(pub u64);
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SenderHandle(pub u64);
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EntityHandle(pub u64);
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorldHandle(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: WorldHandle,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// Serialized rich components can pass through the bridge unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Component {
    Text(String),
    Serialized(String),
    Sequence(Vec<Component>),
    Decorated {
        text: String,
        color: Option<u32>,
        hover: Option<String>,
        click: Option<Click>,
    },
    Interactive {
        text: String,
        click: Click,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    Copy(String),
    Run(String),
    Suggest(String),
    OpenUrl(String),
}

impl Component {
    pub fn copy(text: impl Into<String>, content: impl Into<String>) -> Self {
        Self::Interactive {
            text: text.into(),
            click: Click::Copy(content.into()),
        }
    }

    pub fn run(text: impl Into<String>, command: impl Into<String>) -> Self {
        Self::Interactive {
            text: text.into(),
            click: Click::Run(command.into()),
        }
    }
}

impl From<&str> for Component {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<String> for Component {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// Brigadier accepts either a plain message or a game component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BrigadierMessage {
    Text(String),
    Component(Component),
}

impl From<Component> for BrigadierMessage {
    fn from(component: Component) -> Self {
        Self::Component(component)
    }
}

impl From<BrigadierMessage> for Component {
    fn from(message: BrigadierMessage) -> Self {
        match message {
            BrigadierMessage::Text(text) => Self::Text(text),
            BrigadierMessage::Component(component) => component,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    System,
    Success { inform_admins: bool },
    Failure,
}

pub trait SourceHost {
    fn position(&self, source: SourceHandle) -> Result<[f64; 3], CommandError>;
    /// Native rotation in pitch, yaw order.
    fn rotation(&self, source: SourceHandle) -> Result<[f32; 2], CommandError>;
    fn world(&self, source: SourceHandle) -> Result<WorldHandle, CommandError>;
    fn sender(&self, source: SourceHandle) -> Result<SenderHandle, CommandError>;
    fn executor(&self, source: SourceHandle) -> Result<Option<EntityHandle>, CommandError>;
    fn with_executor(
        &mut self,
        source: SourceHandle,
        executor: EntityHandle,
    ) -> Result<SourceHandle, CommandError>;
    fn is_player(&self, entity: EntityHandle) -> bool;
    fn has_permission(&self, sender: SenderHandle, permission: &str) -> bool;
    fn send(
        &mut self,
        source: SourceHandle,
        component: Component,
        reply: Reply,
    ) -> Result<(), CommandError>;
    fn is_null_source(&self, _source: SourceHandle) -> bool {
        false
    }
    fn sender_is_player(&self, _sender: SenderHandle) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaperCommandSourceStack(pub SourceHandle);

impl PaperCommandSourceStack {
    pub fn location(self, host: &dyn SourceHost) -> Result<Location, CommandError> {
        let [pitch, yaw] = host.rotation(self.0)?;
        Ok(Location {
            world: host.world(self.0)?,
            position: host.position(self.0)?,
            yaw,
            pitch,
        })
    }

    pub fn sender(self, host: &dyn SourceHost) -> Result<SenderHandle, CommandError> {
        host.sender(self.0)
    }

    pub fn executor(self, host: &dyn SourceHost) -> Result<Option<EntityHandle>, CommandError> {
        host.executor(self.0)
    }

    pub fn with_executor(
        self,
        host: &mut dyn SourceHost,
        executor: EntityHandle,
    ) -> Result<Self, CommandError> {
        host.with_executor(self.0, executor).map(Self)
    }

    pub fn entity(self, host: &dyn SourceHost) -> Result<EntityHandle, CommandError> {
        self.executor(host)?.ok_or(CommandError::RequiresEntity)
    }

    pub fn player(self, host: &dyn SourceHost) -> Result<EntityHandle, CommandError> {
        self.executor(host)?
            .filter(|entity| host.is_player(*entity))
            .ok_or(CommandError::RequiresPlayer)
    }

    pub fn send_reply(
        self,
        host: &mut dyn SourceHost,
        message: impl Into<Component>,
    ) -> Result<(), CommandError> {
        host.send(self.0, message.into(), Reply::System)
    }

    pub fn send_success(
        self,
        host: &mut dyn SourceHost,
        message: impl Into<Component>,
        inform_admins: bool,
    ) -> Result<(), CommandError> {
        host.send(self.0, message.into(), Reply::Success { inform_admins })
    }

    pub fn send_failure(
        self,
        host: &mut dyn SourceHost,
        message: impl Into<Component>,
    ) -> Result<(), CommandError> {
        host.send(self.0, message.into(), Reply::Failure)
    }
}
