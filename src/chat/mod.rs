//! Text components, protocol 777 component codecs, and client-side chat state.

mod common;
mod component;
pub mod contents;
mod events;
mod formatted;
pub mod numbers;
mod resolution;
pub mod serialization;
pub mod signed;
mod style;

pub use common::{CommonComponents, ComponentUtils};
pub use component::{Component, MutableComponent, TextEnvironment, ThrowingComponent};
pub use contents::{ComponentContents, KeybindResolver, TranslationArg};
pub use events::{
    ClickAction, ClickEvent, EntityTooltipInfo, HoverAction, HoverEvent, ItemTooltip,
};
pub use formatted::{FormattedText, StyledRun, SubStringSource};
pub use resolution::{LimitBehavior, ResolutionContext, ResolutionSource, ResolvedEntity};
pub use serialization::{CodecError, ComponentSerialization};
pub use style::{FontDescription, LegacyFormat, Style, TextColor};
