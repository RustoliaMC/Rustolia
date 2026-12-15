//! The five dialog layouts exposed by Paper.

use super::super::super::{RegistrySet, Result, check_registry, registries};
use super::{
    ActionButton, Component, DEFAULT_BUTTON_WIDTH, DialogRegistryEntry, fields, range, validate,
};

#[derive(Clone, Debug, PartialEq)]
pub enum DialogType {
    Confirmation(ConfirmationType),
    DialogList(DialogListType),
    MultiAction(MultiActionType),
    Notice(NoticeType),
    ServerLinks(ServerLinksType),
}

impl DialogType {
    pub fn confirmation(yes_button: ActionButton, no_button: ActionButton) -> Self {
        Self::Confirmation(ConfirmationType {
            yes_button,
            no_button,
        })
    }

    pub fn notice(action: Option<ActionButton>) -> Self {
        Self::Notice(NoticeType {
            action: action.unwrap_or_else(|| {
                ActionButton::builder(Component::translatable("gui.ok")).build()
            }),
        })
    }

    pub fn server_links(
        exit_action: Option<ActionButton>,
        columns: i32,
        button_width: i32,
    ) -> Result<Self> {
        Ok(Self::ServerLinks(ServerLinksType::new(
            exit_action,
            columns,
            button_width,
        )?))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmationType {
    pub yes_button: ActionButton,
    pub no_button: ActionButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeType {
    pub action: ActionButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerLinksType {
    pub exit_action: Option<ActionButton>,
    columns: i32,
    button_width: i32,
}

impl ServerLinksType {
    pub fn new(exit_action: Option<ActionButton>, columns: i32, button_width: i32) -> Result<Self> {
        validate(columns > 0, "columns")?;
        range(button_width, 1, 1024, "button_width")?;
        Ok(Self {
            exit_action,
            columns,
            button_width,
        })
    }

    pub fn columns(&self) -> i32 {
        self.columns
    }

    pub fn button_width(&self) -> i32 {
        self.button_width
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogListType {
    dialogs: RegistrySet<DialogRegistryEntry>,
    pub exit_action: Option<ActionButton>,
    columns: i32,
    button_width: i32,
}

impl DialogListType {
    pub fn builder(
        dialogs: impl Into<RegistrySet<DialogRegistryEntry>>,
    ) -> Result<DialogListBuilder> {
        let dialogs = dialogs.into();
        check_registry(registries::DIALOG.key(), dialogs.registry_key().key())?;
        Ok(DialogListBuilder(Self {
            dialogs,
            exit_action: None,
            columns: 2,
            button_width: DEFAULT_BUTTON_WIDTH,
        }))
    }

    pub fn dialogs(&self) -> &RegistrySet<DialogRegistryEntry> {
        &self.dialogs
    }

    pub fn columns(&self) -> i32 {
        self.columns
    }

    pub fn button_width(&self) -> i32 {
        self.button_width
    }
}

pub struct DialogListBuilder(DialogListType);

impl DialogListBuilder {
    fields!(exit_action: Option<ActionButton>);

    pub fn columns(mut self, columns: i32) -> Result<Self> {
        validate(columns > 0, "columns")?;
        self.0.columns = columns;
        Ok(self)
    }

    pub fn button_width(mut self, width: i32) -> Result<Self> {
        range(width, 1, 1024, "button_width")?;
        self.0.button_width = width;
        Ok(self)
    }

    pub fn build(self) -> DialogListType {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MultiActionType {
    actions: Vec<ActionButton>,
    pub exit_action: Option<ActionButton>,
    columns: i32,
}

impl MultiActionType {
    pub fn builder(actions: Vec<ActionButton>) -> Result<MultiActionBuilder> {
        validate(!actions.is_empty(), "actions")?;
        Ok(MultiActionBuilder(Self {
            actions,
            exit_action: None,
            columns: 2,
        }))
    }

    pub fn actions(&self) -> &[ActionButton] {
        &self.actions
    }

    pub fn columns(&self) -> i32 {
        self.columns
    }
}

pub struct MultiActionBuilder(MultiActionType);

impl MultiActionBuilder {
    fields!(exit_action: Option<ActionButton>);

    pub fn columns(mut self, columns: i32) -> Result<Self> {
        validate(columns > 0, "columns")?;
        self.0.columns = columns;
        Ok(self)
    }

    pub fn build(self) -> MultiActionType {
        self.0
    }
}
