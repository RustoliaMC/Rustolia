use crate::{
    chat::{CommonComponents, Component},
    components::{ComponentValueCodec, predicates::HolderSet},
    nbt::{self, Limits},
    protocol::{put_varint, varint},
    registry::RegistrySnapshot,
};

use super::{
    action::{Action, ParsedTemplate},
    body::DialogBody,
    codec::*,
    input::InputControl,
    registry::DIALOG_REGISTRY,
};

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum Dialog {
    Notice(NoticeDialog),
    ServerLinks(ServerLinksDialog),
    DialogList(DialogListDialog),
    MultiAction(MultiActionDialog),
    Confirmation(ConfirmationDialog),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommonButtonData {
    pub label: Component,
    pub tooltip: Option<Component>,
    pub width: i32,
}

impl CommonButtonData {
    pub const DEFAULT_WIDTH: i32 = 150;

    pub fn new(label: Component, width: i32) -> Self {
        Self {
            label,
            tooltip: None,
            width,
        }
    }

    fn read_fields(fields: Fields<'_>) -> Result<Self> {
        Ok(Self {
            label: fields.require("label")?.component()?,
            tooltip: fields.opt("tooltip", Source::component)?,
            width: fields.bounded("width", Self::DEFAULT_WIDTH, Dialog::MAX_WIDTH)?,
        })
    }

    fn write_fields(&self, fields: &mut Object, ops: Ops) -> Result<()> {
        fields.put("label", ops.component(&self.label)?);
        if let Some(tooltip) = &self.tooltip {
            fields.put("tooltip", ops.component(tooltip)?);
        }
        fields.nondefault(
            "width",
            bounded("width", self.width, Dialog::MAX_WIDTH)?,
            Self::DEFAULT_WIDTH,
            |v| ops.int(v),
        );
        Ok(())
    }
}

impl Codec for CommonButtonData {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        Self::read_fields(value.object()?)
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        self.write_fields(&mut fields, ops)?;
        Ok(fields.finish())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionButton {
    pub button: CommonButtonData,
    pub action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommonDialogData {
    pub title: Component,
    pub external_title: Option<Component>,
    pub can_close_with_escape: bool,
    pub pause: bool,
    pub after_action: DialogAction,
    pub body: Vec<DialogBody>,
    pub inputs: Vec<Input>,
}

impl CommonDialogData {
    pub fn new(title: Component) -> Self {
        Self {
            title,
            external_title: None,
            can_close_with_escape: true,
            pause: true,
            after_action: DialogAction::Close,
            body: Vec::new(),
            inputs: Vec::new(),
        }
    }

    pub fn compute_external_title(&self) -> &Component {
        self.external_title.as_ref().unwrap_or(&self.title)
    }

    fn validate(&self) -> Result<()> {
        if self.pause && !self.after_action.will_unpause() {
            return Err(invalid(
                "Dialogs that pause the game must use after_action values that unpause it after user action!",
            ));
        }
        Ok(())
    }

    fn read_fields(fields: Fields<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let data = Self {
            title: fields.require("title")?.component()?,
            external_title: fields.opt("external_title", Source::component)?,
            can_close_with_escape: fields.default(
                "can_close_with_escape",
                true,
                Source::boolean,
            )?,
            pause: fields.default("pause", true, Source::boolean)?,
            after_action: fields.default("after_action", DialogAction::Close, |value| {
                DialogAction::decode(value, registry)
            })?,
            body: fields
                .opt("body", |value| {
                    compact_decode(value, |value| DialogBody::decode(value, registry))
                })?
                .unwrap_or_default(),
            inputs: fields
                .opt("inputs", |value| {
                    value
                        .list()?
                        .into_iter()
                        .map(|value| Input::decode(value, registry))
                        .collect::<Result<_>>()
                })?
                .unwrap_or_default(),
        };
        data.validate()?;
        Ok(data)
    }

    fn write_fields(
        &self,
        fields: &mut Object,
        ops: Ops,
        registry: &impl ComponentValueCodec,
    ) -> Result<()> {
        self.validate()?;
        fields.put("title", ops.component(&self.title)?);
        if let Some(title) = &self.external_title {
            fields.put("external_title", ops.component(title)?);
        }
        fields.nondefault(
            "can_close_with_escape",
            self.can_close_with_escape,
            true,
            |v| ops.boolean(v),
        );
        fields.nondefault("pause", self.pause, true, |v| ops.boolean(v));
        if self.after_action != DialogAction::Close {
            fields.put("after_action", self.after_action.encode(ops, registry)?);
        }
        if !self.body.is_empty() {
            fields.put(
                "body",
                ops.compact_list(encode_list(&self.body, ops, registry)?),
            );
        }
        if !self.inputs.is_empty() {
            fields.put(
                "inputs",
                ops.list(encode_list(&self.inputs, ops, registry)?),
            );
        }
        Ok(())
    }
}

impl Codec for CommonDialogData {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        Self::read_fields(value.object()?, registry)
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        self.write_fields(&mut fields, ops, registry)?;
        Ok(fields.finish())
    }
}

fn compact_decode<'a, T>(
    value: Source<'a>,
    read: impl Fn(Source<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    match value.list() {
        Ok(list) => list.into_iter().map(read).collect(),
        Err(_) => Ok(vec![read(value)?]),
    }
}

fn encode_list<T: Codec>(
    values: &[T],
    ops: Ops,
    registry: &impl ComponentValueCodec,
) -> Result<Vec<Encoded>> {
    values
        .iter()
        .map(|value| value.encode(ops, registry))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DialogAction {
    #[default]
    Close = 0,
    None = 1,
    WaitForResponse = 2,
}

impl DialogAction {
    pub fn will_unpause(self) -> bool {
        self != Self::None
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::None => "none",
            Self::WaitForResponse => "wait_for_response",
        }
    }

    pub fn by_id(id: u32) -> Self {
        match id {
            1 => Self::None,
            2 => Self::WaitForResponse,
            _ => Self::Close,
        }
    }

    pub fn read_network(input: &mut &[u8]) -> Result<Self> {
        varint(input, 5).map(Self::by_id)
    }

    pub fn write_network(self, output: &mut Vec<u8>) {
        put_varint(output, self as usize);
    }
}

impl Codec for DialogAction {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        match value.string()?.as_str() {
            "close" => Ok(Self::Close),
            "none" => Ok(Self::None),
            "wait_for_response" => Ok(Self::WaitForResponse),
            name => Err(invalid(format!("unknown after_action {name}"))),
        }
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        Ok(ops.string(self.name()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub key: String,
    pub control: InputControl,
}

impl Codec for Input {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let key = validate_input_key(value.object()?.require("key")?.string()?)?;
        Ok(Self {
            key,
            control: InputControl::decode(value, registry)?,
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = Object::from_encoded(self.control.encode(ops, registry)?);
        let key = validate_input_key(self.key.clone())?;
        fields.put("key", ops.string(&key));
        Ok(fields.finish())
    }
}

fn validate_input_key(key: String) -> Result<String> {
    if ParsedTemplate::is_valid_variable_name(&key) {
        Ok(key)
    } else {
        Err(invalid(format!("{key} is not a valid input name")))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeDialog {
    pub common: CommonDialogData,
    pub action: ActionButton,
}

impl NoticeDialog {
    pub fn default_action() -> ActionButton {
        ActionButton {
            button: CommonButtonData::new(
                CommonComponents::gui_ok(),
                CommonButtonData::DEFAULT_WIDTH,
            ),
            action: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmationDialog {
    pub common: CommonDialogData,
    pub yes_button: ActionButton,
    pub no_button: ActionButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MultiActionDialog {
    pub common: CommonDialogData,
    pub actions: Vec<ActionButton>,
    pub exit_action: Option<ActionButton>,
    pub columns: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogListDialog {
    pub common: CommonDialogData,
    pub dialogs: DialogHolderSet,
    pub exit_action: Option<ActionButton>,
    pub columns: i32,
    pub button_width: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerLinksDialog {
    pub common: CommonDialogData,
    pub exit_action: Option<ActionButton>,
    pub columns: i32,
    pub button_width: i32,
}

pub trait SimpleDialog {
    fn main_actions(&self) -> Vec<&ActionButton>;
}

impl SimpleDialog for NoticeDialog {
    fn main_actions(&self) -> Vec<&ActionButton> {
        vec![&self.action]
    }
}

impl SimpleDialog for ConfirmationDialog {
    fn main_actions(&self) -> Vec<&ActionButton> {
        vec![&self.yes_button, &self.no_button]
    }
}

pub trait ButtonListDialog {
    fn columns(&self) -> i32;
    fn exit_action(&self) -> Option<&ActionButton>;
    fn on_cancel(&self) -> Option<&Action> {
        self.exit_action().and_then(|button| button.action.as_ref())
    }
}

macro_rules! button_list_dialog {
    ($($ty:ty),+ $(,)?) => {$(
        impl ButtonListDialog for $ty {
            fn columns(&self) -> i32 { self.columns }
            fn exit_action(&self) -> Option<&ActionButton> { self.exit_action.as_ref() }
        }
    )+};
}
button_list_dialog!(MultiActionDialog, DialogListDialog, ServerLinksDialog);

impl Dialog {
    pub const MAX_WIDTH: i32 = 1024;

    pub fn common(&self) -> &CommonDialogData {
        match self {
            Self::Notice(dialog) => &dialog.common,
            Self::ServerLinks(dialog) => &dialog.common,
            Self::DialogList(dialog) => &dialog.common,
            Self::MultiAction(dialog) => &dialog.common,
            Self::Confirmation(dialog) => &dialog.common,
        }
    }

    pub fn type_id(&self) -> &'static str {
        match self {
            Self::Notice(_) => "minecraft:notice",
            Self::ServerLinks(_) => "minecraft:server_links",
            Self::DialogList(_) => "minecraft:dialog_list",
            Self::MultiAction(_) => "minecraft:multi_action",
            Self::Confirmation(_) => "minecraft:confirmation",
        }
    }

    pub fn on_cancel(&self) -> Option<&Action> {
        match self {
            Self::Notice(dialog) => dialog.action.action.as_ref(),
            Self::Confirmation(dialog) => dialog.no_button.action.as_ref(),
            Self::ServerLinks(dialog) => dialog.on_cancel(),
            Self::DialogList(dialog) => dialog.on_cancel(),
            Self::MultiAction(dialog) => dialog.on_cancel(),
        }
    }

    pub fn read_network(input: &mut &[u8], limits: Limits) -> Result<Self> {
        let (tag, count) = nbt::read_network_prefix(input, limits).map_err(invalid)?;
        let dialog = Self::from_nbt_with(&tag, &ContextFree)?;
        *input = &input[count..];
        Ok(dialog)
    }

    pub fn write_network(&self) -> Result<Vec<u8>> {
        nbt::write_network(&self.to_nbt_with(&ContextFree)?).map_err(invalid)
    }
}

struct ContextFree;

impl ComponentValueCodec for ContextFree {
    fn validate_holder(&self, registry: &str, id: &str, _: bool) -> Result<()> {
        if registry == DIALOG_REGISTRY {
            return Err(invalid(format!("a dialog registry is required for {id}")));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DialogHolder {
    Reference(String),
    Inline(Box<Dialog>),
}

impl DialogHolder {
    pub fn read_network(
        input: &mut &[u8],
        registry: &RegistrySnapshot,
        limits: Limits,
    ) -> Result<Self> {
        let mut remaining = *input;
        let id = varint(&mut remaining, 5)?;
        let result = if id == 0 {
            let (tag, count) = nbt::read_network_prefix(remaining, limits).map_err(invalid)?;
            let inline = Dialog::from_nbt_with(&tag, registry)?;
            remaining = &remaining[count..];
            Self::Inline(Box::new(inline))
        } else {
            let name = registry
                .name(DIALOG_REGISTRY, id - 1)
                .ok_or_else(|| invalid(format!("unknown dialog network ID {}", id - 1)))?;
            Self::Reference(name.to_owned())
        };
        *input = remaining;
        Ok(result)
    }

    pub fn write_network(&self, registry: &RegistrySnapshot) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::Inline(dialog) => {
                put_varint(&mut bytes, 0);
                bytes.extend(nbt::write_network(&dialog.to_nbt_with(registry)?).map_err(invalid)?);
            }
            Self::Reference(name) => {
                let name = identifier(name)?;
                let id = registry
                    .id(DIALOG_REGISTRY, &name)
                    .ok_or_else(|| invalid(format!("unknown dialog {name}")))?;
                put_varint(&mut bytes, id as usize + 1);
            }
        }
        Ok(bytes)
    }
}

impl Codec for DialogHolder {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        if let Ok(id) = value.string() {
            let id = identifier(&id)?;
            registry.validate_holder(DIALOG_REGISTRY, &id, false)?;
            Ok(Self::Reference(id))
        } else {
            Ok(Self::Inline(Box::new(Dialog::decode(value, registry)?)))
        }
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        match self {
            Self::Reference(id) => {
                let id = identifier(id)?;
                registry.validate_holder(DIALOG_REGISTRY, &id, false)?;
                Ok(ops.string(&id))
            }
            Self::Inline(dialog) => dialog.encode(ops, registry),
        }
    }
}

/// A dialog holder set may contain inline definitions as well as registry keys.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogHolderSet {
    Tag(String),
    Direct(Vec<DialogHolder>),
}

impl From<HolderSet> for DialogHolderSet {
    fn from(set: HolderSet) -> Self {
        match set {
            HolderSet::Tag(id) => Self::Tag(id),
            HolderSet::Direct(ids) => {
                Self::Direct(ids.into_iter().map(DialogHolder::Reference).collect())
            }
        }
    }
}

impl Codec for DialogHolderSet {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        if let Ok(text) = value.string()
            && let Some(id) = text.strip_prefix('#')
        {
            let id = tag_id(id)?;
            registry.validate_holder(DIALOG_REGISTRY, &id, true)?;
            return Ok(Self::Tag(id));
        }
        Ok(Self::Direct(compact_decode(value, |v| {
            DialogHolder::decode(v, registry)
        })?))
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        match self {
            Self::Tag(id) => {
                let id = tag_id(id)?;
                registry.validate_holder(DIALOG_REGISTRY, &id, true)?;
                Ok(ops.string(&format!("#{id}")))
            }
            Self::Direct(holders) => Ok(ops.compact_list(encode_list(holders, ops, registry)?)),
        }
    }
}

impl Codec for ActionButton {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        Ok(Self {
            button: CommonButtonData::read_fields(fields)?,
            action: fields.opt("action", |v| Action::decode(v, registry))?,
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        self.button.write_fields(&mut fields, ops)?;
        if let Some(action) = &self.action {
            fields.put("action", action.encode(ops, registry)?);
        }
        Ok(fields.finish())
    }
}

impl Codec for Dialog {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        let kind = fields.require("type")?.id()?;
        let common = CommonDialogData::read_fields(fields, registry)?;
        let button = |value| ActionButton::decode(value, registry);
        let exit = || fields.opt("exit_action", button);
        let columns = || fields.bounded("columns", 2, i32::MAX);
        let button_width = || {
            fields.bounded(
                "button_width",
                CommonButtonData::DEFAULT_WIDTH,
                Self::MAX_WIDTH,
            )
        };
        Ok(match kind.as_str() {
            "minecraft:notice" => Self::Notice(NoticeDialog {
                common,
                action: fields
                    .opt("action", button)?
                    .unwrap_or_else(NoticeDialog::default_action),
            }),
            "minecraft:confirmation" => Self::Confirmation(ConfirmationDialog {
                common,
                yes_button: button(fields.require("yes")?)?,
                no_button: button(fields.require("no")?)?,
            }),
            "minecraft:server_links" => Self::ServerLinks(ServerLinksDialog {
                common,
                exit_action: exit()?,
                columns: columns()?,
                button_width: button_width()?,
            }),
            "minecraft:dialog_list" => Self::DialogList(DialogListDialog {
                common,
                dialogs: DialogHolderSet::decode(fields.require("dialogs")?, registry)?,
                exit_action: exit()?,
                columns: columns()?,
                button_width: button_width()?,
            }),
            "minecraft:multi_action" => {
                let actions = fields
                    .require("actions")?
                    .list()?
                    .into_iter()
                    .map(button)
                    .collect::<Result<Vec<_>>>()?;
                if actions.is_empty() {
                    return Err(invalid("actions must not be empty"));
                }
                Self::MultiAction(MultiActionDialog {
                    common,
                    actions,
                    exit_action: exit()?,
                    columns: columns()?,
                })
            }
            _ => return Err(invalid(format!("unknown dialog type {kind}"))),
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        fields.put("type", ops.string(self.type_id()));
        self.common().write_fields(&mut fields, ops, registry)?;
        let button_list: &dyn ButtonListDialog = match self {
            Self::Notice(dialog) => {
                if dialog.action != NoticeDialog::default_action() {
                    fields.put("action", dialog.action.encode(ops, registry)?);
                }
                return Ok(fields.finish());
            }
            Self::Confirmation(dialog) => {
                fields.put("yes", dialog.yes_button.encode(ops, registry)?);
                fields.put("no", dialog.no_button.encode(ops, registry)?);
                return Ok(fields.finish());
            }
            Self::ServerLinks(dialog) => {
                write_button_width(&mut fields, ops, dialog.button_width)?;
                dialog
            }
            Self::DialogList(dialog) => {
                fields.put("dialogs", dialog.dialogs.encode(ops, registry)?);
                write_button_width(&mut fields, ops, dialog.button_width)?;
                dialog
            }
            Self::MultiAction(dialog) => {
                if dialog.actions.is_empty() {
                    return Err(invalid("actions must not be empty"));
                }
                fields.put(
                    "actions",
                    ops.list(encode_list(&dialog.actions, ops, registry)?),
                );
                dialog
            }
        };
        if let Some(exit) = button_list.exit_action() {
            fields.put("exit_action", exit.encode(ops, registry)?);
        }
        fields.nondefault(
            "columns",
            bounded("columns", button_list.columns(), i32::MAX)?,
            2,
            |v| ops.int(v),
        );
        Ok(fields.finish())
    }
}

fn write_button_width(fields: &mut Object, ops: Ops, width: i32) -> Result<()> {
    fields.nondefault(
        "button_width",
        bounded("button_width", width, Dialog::MAX_WIDTH)?,
        CommonButtonData::DEFAULT_WIDTH,
        |v| ops.int(v),
    );
    Ok(())
}

data_codec!(
    Dialog,
    DialogAction,
    DialogHolder,
    DialogHolderSet,
    Input,
    ActionButton,
    CommonButtonData,
    CommonDialogData,
);
