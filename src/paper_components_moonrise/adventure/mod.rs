//! Paper Adventure codecs, presentation, and host-facing event bridges.

mod codecs;
mod component_values;
mod events;
mod legacy;
mod presentation;
mod snbt;

pub use super::components::{Key, Sound, resolve_sound};
pub use crate::chat::{
    ClickEvent, Component, ComponentContents, EntityTooltipInfo, HoverEvent, ItemTooltip, Style,
    TextColor,
};
pub use codecs::*;
pub use component_values::*;
pub use events::*;
pub use legacy::*;
pub use presentation::*;
pub use snbt::*;

use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdventureError(pub String);

impl std::fmt::Display for AdventureError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for AdventureError {}

impl From<crate::chat::CodecError> for AdventureError {
    fn from(error: crate::chat::CodecError) -> Self {
        Self(error.to_string())
    }
}
impl From<serde_json::Error> for AdventureError {
    fn from(error: serde_json::Error) -> Self {
        Self(error.to_string())
    }
}
impl From<std::io::Error> for AdventureError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// A native-facing component keeps the original Adventure tree and caches deep conversion.
#[derive(Clone, Debug)]
pub struct AdventureComponent {
    original: Arc<Component>,
    converted: Arc<OnceLock<Result<Component, AdventureError>>>,
}

impl AdventureComponent {
    pub fn new(component: Component) -> Self {
        Self {
            original: Arc::new(component),
            converted: Arc::new(OnceLock::new()),
        }
    }

    pub fn original(&self) -> &Component {
        &self.original
    }

    pub fn deep_converted(&self) -> Result<&Component, AdventureError> {
        self.converted
            .get_or_init(|| WrapperAwareSerializer::serialize(&self.original))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn deep_converted_if_present(&self) -> Option<&Component> {
        self.converted.get().and_then(|result| result.as_ref().ok())
    }
}

pub struct WrapperAwareSerializer;

pub enum VanillaComponent {
    Native(Box<Component>),
    Wrapped(AdventureComponent),
}

impl WrapperAwareSerializer {
    pub fn deserialize(component: &VanillaComponent) -> Component {
        match component {
            VanillaComponent::Native(component) => component.as_ref().clone(),
            VanillaComponent::Wrapped(wrapper) => wrapper.original().clone(),
        }
    }

    pub fn serialize(component: &Component) -> Result<Component, AdventureError> {
        let nbt = AdventureCodecs::to_nbt(component)?;
        Ok(crate::chat::ComponentSerialization::from_nbt(&nbt)?)
    }
}

pub struct PaperAdventure;

impl PaperAdventure {
    pub fn as_adventure(component: Option<&VanillaComponent>) -> Component {
        component
            .map(WrapperAwareSerializer::deserialize)
            .unwrap_or_else(Component::empty)
    }
    pub fn as_vanilla(component: Option<Component>) -> Option<VanillaComponent> {
        component.map(|component| VanillaComponent::Wrapped(AdventureComponent::new(component)))
    }
    pub fn as_vanilla_null_to_empty(component: Option<Component>) -> VanillaComponent {
        Self::as_vanilla(component)
            .unwrap_or_else(|| VanillaComponent::Native(Box::new(Component::empty())))
    }
    pub fn as_vanilla_style(style: &Style) -> Result<Style, AdventureError> {
        let mut component = Component::empty();
        component.style = style.clone();
        Ok(WrapperAwareSerializer::serialize(&component)?.style)
    }

    pub fn as_adventure_style(style: &Style) -> Result<Style, AdventureError> {
        AdventureCodecs::style_from_json(AdventureCodecs::style_to_json(style)?)
    }

    pub fn as_plain(
        component: &Component,
        locale: &LocaleAwareOps<'_>,
    ) -> Result<String, AdventureError> {
        PlainTextComponentSerializer::serialize(&locale.localize(component))
    }
    pub fn as_json_string(
        component: &Component,
        locale: &LocaleAwareOps<'_>,
    ) -> Result<String, AdventureError> {
        GsonComponentSerializer::serialize(&locale.localize(component))
    }
}

pub const LOCALE_ATTRIBUTE: &str = "adventure:locale";
pub const DEFAULT_FLATTENER_NESTING_LIMIT: usize = 30;
