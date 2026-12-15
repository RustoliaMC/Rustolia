//! Paper's Minecraft 26.3 dialog definitions, inline dialogs, and response view.

mod action;
mod input;
mod variable_chars;

pub use action::*;
pub use input::*;

use super::{
    Key,
    persistence::{Compound, Tag},
    text::Component,
};
use std::num::NonZeroI32;

pub const CUSTOM_OPTIONS: &str = "minecraft:custom_options";
pub const QUICK_ACTIONS: &str = "minecraft:quick_actions";
pub const SERVER_LINKS: &str = "minecraft:server_links";
const MAX_WIDTH: i32 = 1024;
const BUTTON_WIDTH: i32 = 150;
const MESSAGE_WIDTH: i32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogError {
    InvalidWidth,
    InvalidHeight,
    InvalidColumns,
    InvalidVariable,
    InvalidLength,
    InvalidInitial,
    InvalidStep,
    InvalidMaxLines,
    MissingOptions,
    MultipleInitialOptions,
    MissingActions,
    PauseRequiresAfterAction,
    InvalidTemplate,
    CommandTooLong,
}

fn width(value: i32, limit: i32) -> Result<i32, DialogError> {
    (1..=limit)
        .contains(&value)
        .then_some(value)
        .ok_or(DialogError::InvalidWidth)
}

fn columns(value: i32) -> Result<NonZeroI32, DialogError> {
    NonZeroI32::new(value)
        .filter(|value| value.get() > 0)
        .ok_or(DialogError::InvalidColumns)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DialogAfterAction {
    #[default]
    Close,
    None,
    WaitForResponse,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogBase<I> {
    pub title: Component,
    pub external_title: Option<Component>,
    pub can_close_with_escape: bool,
    pause: bool,
    after_action: DialogAfterAction,
    pub body: Vec<DialogBody<I>>,
    pub inputs: Vec<DialogInput>,
}
impl<I> DialogBase<I> {
    pub fn new(title: impl Into<Component>) -> Self {
        Self {
            title: title.into(),
            external_title: None,
            can_close_with_escape: true,
            pause: true,
            after_action: DialogAfterAction::Close,
            body: Vec::new(),
            inputs: Vec::new(),
        }
    }
    pub fn pause(&self) -> bool {
        self.pause
    }
    pub fn after_action(&self) -> DialogAfterAction {
        self.after_action
    }
    pub fn set_behavior(
        &mut self,
        pause: bool,
        after_action: DialogAfterAction,
    ) -> Result<&mut Self, DialogError> {
        if pause && after_action == DialogAfterAction::None {
            return Err(DialogError::PauseRequiresAfterAction);
        }
        self.pause = pause;
        self.after_action = after_action;
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogBody<I> {
    PlainMessage(PlainMessageDialogBody),
    Item(ItemDialogBody<I>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainMessageDialogBody {
    pub contents: Component,
    width: i32,
}
impl PlainMessageDialogBody {
    pub fn new(contents: impl Into<Component>) -> Self {
        Self {
            contents: contents.into(),
            width: MESSAGE_WIDTH,
        }
    }
    pub fn with_width(mut self, value: i32) -> Result<Self, DialogError> {
        self.width = width(value, MAX_WIDTH)?;
        Ok(self)
    }
    pub fn width(&self) -> i32 {
        self.width
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDialogBody<I> {
    pub item: I,
    pub description: Option<PlainMessageDialogBody>,
    pub show_decorations: bool,
    pub show_tooltip: bool,
    dimensions: (i32, i32),
}
impl<I> ItemDialogBody<I> {
    pub fn new(item: I) -> Self {
        Self {
            item,
            description: None,
            show_decorations: true,
            show_tooltip: true,
            dimensions: (16, 16),
        }
    }
    pub fn with_dimensions(mut self, horizontal: i32, vertical: i32) -> Result<Self, DialogError> {
        let horizontal = width(horizontal, 256)?;
        if !(1..=256).contains(&vertical) {
            return Err(DialogError::InvalidHeight);
        }
        self.dimensions = (horizontal, vertical);
        Ok(self)
    }
    pub fn width(&self) -> i32 {
        self.dimensions.0
    }
    pub fn height(&self) -> i32 {
        self.dimensions.1
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionButton {
    pub label: Component,
    pub tooltip: Option<Component>,
    width: i32,
    pub action: Option<DialogAction>,
}
impl ActionButton {
    pub fn new(label: impl Into<Component>) -> Self {
        Self {
            label: label.into(),
            tooltip: None,
            width: BUTTON_WIDTH,
            action: None,
        }
    }
    pub fn with_width(mut self, value: i32) -> Result<Self, DialogError> {
        self.width = width(value, MAX_WIDTH)?;
        Ok(self)
    }
    pub fn width(&self) -> i32 {
        self.width
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogSet {
    Keys(Vec<Key>),
    Tag(Key),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogType {
    Confirmation {
        yes_button: Box<ActionButton>,
        no_button: Box<ActionButton>,
    },
    DialogList(DialogListType),
    MultiAction(MultiActionType),
    Notice(ActionButton),
    ServerLinks(ServerLinksType),
}

impl DialogType {
    pub fn confirmation(yes_button: ActionButton, no_button: ActionButton) -> Self {
        Self::Confirmation {
            yes_button: Box::new(yes_button),
            no_button: Box::new(no_button),
        }
    }
    pub fn notice() -> Self {
        Self::Notice(ActionButton::new(Component::translatable(
            "gui.ok",
            Vec::new(),
        )))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MultiActionType {
    actions: Vec<ActionButton>,
    pub exit_action: Option<ActionButton>,
    columns: NonZeroI32,
}
impl MultiActionType {
    pub fn new(
        actions: Vec<ActionButton>,
        exit_action: Option<ActionButton>,
        count: i32,
    ) -> Result<Self, DialogError> {
        if actions.is_empty() {
            return Err(DialogError::MissingActions);
        }
        Ok(Self {
            actions,
            exit_action,
            columns: columns(count)?,
        })
    }
    pub fn actions(&self) -> &[ActionButton] {
        &self.actions
    }
    pub fn columns(&self) -> i32 {
        self.columns.get()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServerLinksType {
    pub exit_action: Option<ActionButton>,
    columns: NonZeroI32,
    button_width: i32,
}
impl ServerLinksType {
    pub fn new(
        exit_action: Option<ActionButton>,
        count: i32,
        button_width: i32,
    ) -> Result<Self, DialogError> {
        Ok(Self {
            exit_action,
            columns: columns(count)?,
            button_width: width(button_width, MAX_WIDTH)?,
        })
    }
    pub fn columns(&self) -> i32 {
        self.columns.get()
    }
    pub fn button_width(&self) -> i32 {
        self.button_width
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogListType {
    pub dialogs: DialogSet,
    pub exit_action: Option<ActionButton>,
    columns: NonZeroI32,
    button_width: i32,
}
impl DialogListType {
    pub fn new(
        dialogs: DialogSet,
        exit_action: Option<ActionButton>,
        count: i32,
        button_width: i32,
    ) -> Result<Self, DialogError> {
        Ok(Self {
            dialogs,
            exit_action,
            columns: columns(count)?,
            button_width: width(button_width, MAX_WIDTH)?,
        })
    }
    pub fn columns(&self) -> i32 {
        self.columns.get()
    }
    pub fn button_width(&self) -> i32 {
        self.button_width
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog<I> {
    pub base: DialogBase<I>,
    pub kind: DialogType,
    key: Option<Key>,
}
impl<I> Dialog<I> {
    pub fn create(base: DialogBase<I>, kind: DialogType) -> Self {
        Self {
            base,
            kind,
            key: None,
        }
    }
    pub fn registered(key: Key, base: DialogBase<I>, kind: DialogType) -> Self {
        Self {
            base,
            kind,
            key: Some(key),
        }
    }
    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogResponseView {
    payload: Compound,
}
impl DialogResponseView {
    pub fn new(payload: Compound) -> Self {
        Self { payload }
    }
    pub fn payload(&self) -> &Compound {
        &self.payload
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        if let Tag::String(value) = self.payload.get(key)? {
            Some(value)
        } else {
            None
        }
    }
    pub fn boolean(&self, key: &str) -> Option<bool> {
        fn numeric_floor(value: f64) -> i32 {
            let truncated = value as i32;
            if value < f64::from(truncated) {
                truncated.wrapping_sub(1)
            } else {
                truncated
            }
        }
        let byte = match *self.payload.get(key)? {
            Tag::Byte(value) => value,
            Tag::Short(value) => value as i8,
            Tag::Int(value) => value as i8,
            Tag::Long(value) => value as i8,
            Tag::Float(value) => numeric_floor(value.into()) as i8,
            Tag::Double(value) => numeric_floor(value) as i8,
            _ => return None,
        };
        Some(byte != 0)
    }
    pub fn float(&self, key: &str) -> Option<f32> {
        Some(match *self.payload.get(key)? {
            Tag::Byte(value) => value.into(),
            Tag::Short(value) => value.into(),
            Tag::Int(value) => value as f32,
            Tag::Long(value) => value as f32,
            Tag::Float(value) => value,
            Tag::Double(value) => value as f32,
            _ => return None,
        })
    }
}
