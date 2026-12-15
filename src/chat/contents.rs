//! Component content variants and their command and rendering inputs.

use super::{Component, FontDescription};
use crate::nbt::{Compound, NbtString, Tag};
use serde_json::Number;
use std::{
    fmt,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComponentContents {
    Plain(PlainTextContents),
    Translatable(TranslatableContents),
    Keybind(KeybindContents),
    Score(ScoreContents),
    Selector(SelectorContents),
    Nbt(NbtContents),
    Object(ObjectContents),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlainTextContents {
    text: String,
    original: Option<NbtString>,
}

impl PlainTextContents {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            original: None,
        }
    }

    pub fn from_nbt(original: &NbtString) -> Self {
        match String::from_utf16(original.as_utf16()) {
            Ok(text) => Self::new(text),
            Err(_) => Self {
                text: original.to_string_lossy(),
                original: Some(original.clone()),
            },
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn as_nbt_string(&self) -> NbtString {
        self.original
            .clone()
            .unwrap_or_else(|| self.text.as_str().into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum TranslationArg {
    String(String),
    Utf16(NbtString),
    Boolean(bool),
    Number(Number),
    NbtNumber(Tag),
    Component(Component),
    Null,
}

impl From<Component> for TranslationArg {
    fn from(value: Component) -> Self {
        Self::Component(value)
    }
}
impl From<i64> for TranslationArg {
    fn from(value: i64) -> Self {
        Self::Number(value.into())
    }
}
impl From<String> for TranslationArg {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslatableContents {
    pub key: String,
    pub fallback: Option<String>,
    pub args: Vec<TranslationArg>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslatableFormatException {
    UnsupportedFormat,
    InvalidIndex(usize),
}

impl fmt::Display for TranslatableFormatException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => f.write_str("unsupported translation format"),
            Self::InvalidIndex(index) => write!(f, "invalid translation argument index {index}"),
        }
    }
}
impl std::error::Error for TranslatableFormatException {}

pub(crate) enum TranslationPart<'a> {
    Text(&'a str),
    Arg(&'a TranslationArg),
}

impl TranslatableContents {
    pub(crate) fn decompose<'a>(
        &'a self,
        mut template: &'a str,
    ) -> Result<Vec<TranslationPart<'a>>, TranslatableFormatException> {
        use TranslatableFormatException::{InvalidIndex, UnsupportedFormat};
        let mut parts = Vec::new();
        let mut implicit = 0;
        while let Some((prefix, rest)) = template.split_once('%') {
            if !prefix.is_empty() {
                parts.push(TranslationPart::Text(prefix));
            }
            if let Some(tail) = rest.strip_prefix('%') {
                parts.push(TranslationPart::Text("%"));
                template = tail;
                continue;
            }
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let (index, specifier) = if digits == 0 {
                let index = implicit;
                implicit += 1;
                (index, rest)
            } else {
                let index = rest[..digits]
                    .parse::<i32>()
                    .map_err(|_| UnsupportedFormat)?;
                let index = usize::try_from(index - 1).map_err(|_| InvalidIndex(0))?;
                (
                    index,
                    rest[digits..].strip_prefix('$').ok_or(UnsupportedFormat)?,
                )
            };
            template = specifier.strip_prefix('s').ok_or(UnsupportedFormat)?;
            parts.push(TranslationPart::Arg(
                self.args.get(index).ok_or(InvalidIndex(index))?,
            ));
        }
        if !template.is_empty() {
            parts.push(TranslationPart::Text(template));
        }
        Ok(parts)
    }

    pub fn validate_template(&self, template: &str) -> Result<(), TranslatableFormatException> {
        self.decompose(template).map(|_| ())
    }
}

pub type KeybindSupplier = Arc<dyn Fn() -> Component + Send + Sync>;

pub trait KeybindResolver {
    fn resolve(&self, key: &str) -> KeybindSupplier;
}

#[derive(Clone)]
pub struct KeybindContents {
    pub name: String,
    supplier: OnceLock<KeybindSupplier>,
}

impl KeybindContents {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            supplier: OnceLock::new(),
        }
    }

    pub(crate) fn value(&self, resolver: &dyn KeybindResolver) -> Component {
        self.supplier.get_or_init(|| resolver.resolve(&self.name))()
    }
}
impl fmt::Debug for KeybindContents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("KeybindContents").field(&self.name).finish()
    }
}
impl PartialEq for KeybindContents {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}
impl Eq for KeybindContents {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreContents {
    pub name: String,
    pub objective: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectorContents {
    pub selector: String,
    pub separator: Option<Box<Component>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NbtContents {
    pub path: String,
    pub interpret: bool,
    pub plain: bool,
    pub separator: Option<Box<Component>>,
    pub source: DataSource,
}

/// Data source variants and their discriminator names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataSource {
    Entity(EntityDataSource),
    Block(BlockDataSource),
    Storage(StorageDataSource),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityDataSource(pub String);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDataSource(pub String);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageDataSource(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectContents {
    pub info: ObjectInfo,
    pub fallback: Option<Box<Component>>,
}

/// Object variants and their discriminator names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectInfo {
    Atlas(AtlasSprite),
    Player(PlayerSprite),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasSprite {
    pub atlas: String,
    pub sprite: String,
}

impl AtlasSprite {
    pub const DEFAULT_ATLAS: &'static str = "minecraft:blocks";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSprite {
    pub player: Compound,
    pub hat: bool,
}

impl ObjectInfo {
    pub fn font_description(&self) -> FontDescription {
        match self {
            Self::Atlas(sprite) => FontDescription::AtlasSprite {
                atlas: sprite.atlas.clone(),
                sprite: sprite.sprite.clone(),
            },
            Self::Player(sprite) => FontDescription::PlayerSprite {
                profile: sprite.player.clone(),
                hat: sprite.hat,
            },
        }
    }

    pub fn default_fallback(&self) -> String {
        fn short(id: &str) -> &str {
            id.strip_prefix("minecraft:").unwrap_or(id)
        }
        match self {
            Self::Atlas(sprite) if sprite.atlas == AtlasSprite::DEFAULT_ATLAS => {
                format!("[{}]", short(&sprite.sprite))
            }
            Self::Atlas(sprite) => format!("[{}@{}]", short(&sprite.sprite), short(&sprite.atlas)),
            Self::Player(sprite) => match sprite.player.get("name") {
                Some(Tag::String(name)) => format!("[{} head]", name.to_string_lossy()),
                _ => "[unknown player head]".into(),
            },
        }
    }
}
