//! Dialog actions and the host interface for callback registration.

use super::super::super::{Key, Result};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClickEvent {
    OpenUrl(String),
    OpenFile(String),
    RunCommand(String),
    SuggestCommand(String),
    ChangePage(i32),
    CopyToClipboard(String),
    ShowDialog(Key),
    Custom { id: Key, additions: Option<String> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandTemplateAction {
    pub template: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaticAction {
    pub value: ClickEvent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CustomClickAction {
    pub id: Key,
    /// Encoded binary tag data supplied by the host.
    pub additions: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DialogAction {
    CommandTemplate(CommandTemplateAction),
    CustomClick(CustomClickAction),
    Static(StaticAction),
}

impl DialogAction {
    pub fn command_template(template: impl Into<String>) -> Self {
        Self::CommandTemplate(CommandTemplateAction {
            template: template.into(),
        })
    }

    pub fn static_action(value: ClickEvent) -> Self {
        Self::Static(StaticAction { value })
    }

    pub fn custom_click(id: Key, additions: Option<String>) -> Self {
        Self::CustomClick(CustomClickAction { id, additions })
    }

    pub fn callback(
        provider: &mut impl DialogInstancesProvider,
        callback: impl DialogActionCallback + 'static,
        options: CallbackOptions,
    ) -> Result<Self> {
        Ok(Self::CustomClick(
            provider.register(Box::new(callback), options)?,
        ))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallbackOptions {
    /// An absent limit permits repeated use.
    pub uses: Option<u32>,
    pub lifetime: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputValue {
    Boolean(bool),
    Number(f32),
    Text(String),
}

pub type DialogResponse = BTreeMap<String, InputValue>;

pub trait Audience {
    fn send_message(&mut self, message: &super::Component);
}

pub trait DialogActionCallback: Send + Sync {
    fn accept(&self, response: &DialogResponse, audience: &mut dyn Audience);
}

impl<F> DialogActionCallback for F
where
    F: Fn(&DialogResponse, &mut dyn Audience) + Send + Sync,
{
    fn accept(&self, response: &DialogResponse, audience: &mut dyn Audience) {
        self(response, audience);
    }
}

/// Hosts supply the callback dispatch and wire representation. All pure dialog
/// constructors are provided by this module and its sibling modules.
pub trait DialogInstancesProvider {
    fn register(
        &mut self,
        callback: Box<dyn DialogActionCallback>,
        options: CallbackOptions,
    ) -> Result<CustomClickAction>;
}
