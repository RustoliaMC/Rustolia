//! Standalone dialog registry data and constructors.

pub mod action;
pub mod body;
pub mod input;
pub mod types;

use super::super::{Registry, RegistryValueSetBuilder, Result, check_registry, registries};
use super::{Component, RegistryBuilder, range, validate};
use action::DialogAction;
use body::DialogBody;
use input::DialogInput;
use types::DialogType;

// The dialog builders consume self, so chains end with build without a clone.
macro_rules! fields {
    ($($field:ident: $ty:ty),* $(,)?) => {$(
        pub fn $field(mut self, value: $ty) -> Self {
            self.0.$field = value;
            self
        }
    )*};
}
use fields;

pub const DEFAULT_BUTTON_WIDTH: i32 = 150;
pub const DEFAULT_MESSAGE_WIDTH: i32 = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct ActionButton {
    pub label: Component,
    pub tooltip: Option<Component>,
    width: i32,
    pub action: Option<DialogAction>,
}

impl ActionButton {
    pub fn new(
        label: Component,
        tooltip: Option<Component>,
        width: i32,
        action: Option<DialogAction>,
    ) -> Result<Self> {
        Ok(Self::builder(label)
            .tooltip(tooltip)
            .width(width)?
            .action(action)
            .build())
    }

    pub fn builder(label: Component) -> ActionButtonBuilder {
        ActionButtonBuilder(Self {
            label,
            tooltip: None,
            width: DEFAULT_BUTTON_WIDTH,
            action: None,
        })
    }

    pub fn width(&self) -> i32 {
        self.width
    }
}

pub struct ActionButtonBuilder(ActionButton);

impl ActionButtonBuilder {
    fields!(tooltip: Option<Component>, action: Option<DialogAction>);

    pub fn width(mut self, width: i32) -> Result<Self> {
        range(width, 1, 1024, "width")?;
        self.0.width = width;
        Ok(self)
    }

    pub fn build(self) -> ActionButton {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogAfterAction {
    Close,
    None,
    WaitForResponse,
}

impl DialogAfterAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::None => "none",
            Self::WaitForResponse => "wait_for_response",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogBase {
    pub title: Component,
    pub external_title: Option<Component>,
    pub can_close_with_escape: bool,
    pause: bool,
    after_action: DialogAfterAction,
    body: Vec<DialogBody>,
    inputs: Vec<DialogInput>,
}

impl DialogBase {
    pub fn builder(title: Component) -> DialogBaseBuilder {
        DialogBaseBuilder(Self {
            title,
            external_title: None,
            can_close_with_escape: true,
            pause: true,
            after_action: DialogAfterAction::Close,
            body: Vec::new(),
            inputs: Vec::new(),
        })
    }

    pub fn pause(&self) -> bool {
        self.pause
    }

    pub fn after_action(&self) -> DialogAfterAction {
        self.after_action
    }

    pub fn body(&self) -> &[DialogBody] {
        &self.body
    }

    pub fn inputs(&self) -> &[DialogInput] {
        &self.inputs
    }
}

pub struct DialogBaseBuilder(DialogBase);

impl DialogBaseBuilder {
    fields!(
        external_title: Option<Component>, can_close_with_escape: bool, pause: bool,
        after_action: DialogAfterAction, body: Vec<DialogBody>, inputs: Vec<DialogInput>,
    );

    pub fn build(self) -> Result<DialogBase> {
        validate(
            !self.0.pause || self.0.after_action != DialogAfterAction::None,
            "after_action",
        )?;
        Ok(self.0)
    }
}

entry!(DialogRegistryEntry, DialogBuilder {
    required { base: DialogBase => set_base; dialog_type: DialogType => set_type; }
    defaults {}
});

impl DialogBuilder {
    pub fn registry_value_set(
        &self,
    ) -> RegistryValueSetBuilder<'static, DialogRegistryEntry, Self> {
        RegistryValueSetBuilder::new(registries::DIALOG)
    }

    pub fn registry_value_set_with<'a>(
        &self,
        registry: &'a Registry<DialogRegistryEntry>,
    ) -> Result<RegistryValueSetBuilder<'a, DialogRegistryEntry, Self>> {
        check_registry(registries::DIALOG.key(), registry.registry_key().key())?;
        Ok(RegistryValueSetBuilder::with_registry(registry))
    }
}
