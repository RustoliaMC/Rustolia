use super::{Component, TranslationArg};
use crate::nbt::{Compound, Tag};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    OpenUrl,
    OpenFile,
    RunCommand,
    SuggestCommand,
    ShowDialog,
    ChangePage,
    CopyToClipboard,
    Custom,
}

impl ClickAction {
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenUrl => "open_url",
            Self::OpenFile => "open_file",
            Self::RunCommand => "run_command",
            Self::SuggestCommand => "suggest_command",
            Self::ShowDialog => "show_dialog",
            Self::ChangePage => "change_page",
            Self::CopyToClipboard => "copy_to_clipboard",
            Self::Custom => "custom",
        }
    }

    pub fn allowed_from_server(self) -> bool {
        self != Self::OpenFile
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClickEvent {
    OpenUrl(String),
    OpenFile(String),
    RunCommand(String),
    SuggestCommand(String),
    ShowDialog(Tag),
    ChangePage(i32),
    CopyToClipboard(String),
    Custom { id: String, payload: Option<Tag> },
}

impl ClickEvent {
    pub fn action(&self) -> ClickAction {
        match self {
            Self::OpenUrl(_) => ClickAction::OpenUrl,
            Self::OpenFile(_) => ClickAction::OpenFile,
            Self::RunCommand(_) => ClickAction::RunCommand,
            Self::SuggestCommand(_) => ClickAction::SuggestCommand,
            Self::ShowDialog(_) => ClickAction::ShowDialog,
            Self::ChangePage(_) => ClickAction::ChangePage,
            Self::CopyToClipboard(_) => ClickAction::CopyToClipboard,
            Self::Custom { .. } => ClickAction::Custom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverAction {
    ShowText,
    ShowItem,
    ShowEntity,
}

impl HoverAction {
    pub fn name(self) -> &'static str {
        match self {
            Self::ShowText => "show_text",
            Self::ShowItem => "show_item",
            Self::ShowEntity => "show_entity",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemTooltip {
    pub id: String,
    pub count: i32,
    pub components: Compound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityTooltipInfo {
    pub id: String,
    pub uuid: [u8; 16],
    pub name: Option<Component>,
}

impl EntityTooltipInfo {
    pub fn tooltip_lines(&self) -> Vec<Component> {
        let mut result: Vec<_> = self.name.iter().cloned().collect();
        let (namespace, path) = self.id.split_once(':').unwrap_or(("minecraft", &self.id));
        let description = Component::translatable(
            format!("entity.{namespace}.{}", path.replace('/', ".")),
            vec![],
        );
        result.push(Component::translatable(
            "gui.entity_tooltip.type",
            vec![TranslationArg::from(description)],
        ));
        let [a, b, c, d] = self
            .uuid
            .as_chunks::<4>()
            .0
            .try_into()
            .expect("UUID has four words");
        let (a, b, c, d) = (
            u32::from_be_bytes(a),
            u32::from_be_bytes(b),
            u32::from_be_bytes(c),
            u32::from_be_bytes(d),
        );
        result.push(Component::literal(format!(
            "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
            b >> 16,
            b & 0xffff,
            c >> 16,
            c & 0xffff
        )));
        result
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoverEvent {
    ShowText(Component),
    ShowItem(ItemTooltip),
    ShowEntity(EntityTooltipInfo),
}

impl HoverEvent {
    pub fn action(&self) -> HoverAction {
        match self {
            Self::ShowText(_) => HoverAction::ShowText,
            Self::ShowItem(_) => HoverAction::ShowItem,
            Self::ShowEntity(_) => HoverAction::ShowEntity,
        }
    }
}
