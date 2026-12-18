//! `org.bukkit.map` map rendering contracts.
//!
//! Faithful Rust ports of the map colour palette, the built-in bitmap font and
//! the cursor/view value objects. The pixel-buffer and world-bound services
//! ([`MapCanvas`], [`MapView`]) are traits; the [`MapPalette`] colour tables and
//! [`MinecraftFont`] glyph widths are computed exactly as in Paper.

mod cursor;
mod font;
mod font_table;
mod palette;
mod palette_table;
mod view;

pub use cursor::{MapCursor, MapCursorCollection, MapCursorType};
pub use font::{CharacterSprite, MapFont, MinecraftFont};
pub use palette::magic as palette_magic;
pub use palette::{MapPalette, Rgba};
pub use view::{MapCanvas, MapRenderer, MapView, MapViewScale};
