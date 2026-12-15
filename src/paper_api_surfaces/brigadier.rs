use super::text::Component;

/// A Brigadier message can carry a rich component or a plain message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Plain(String),
    Component(Component),
}

pub struct PaperBrigadier;
impl PaperBrigadier {
    pub fn message(component: impl Into<Component>) -> Message {
        Message::Component(component.into())
    }
    pub fn component_from_message(message: Message) -> Component {
        match message {
            Message::Plain(text) => Component::text(text),
            Message::Component(component) => component,
        }
    }
}
