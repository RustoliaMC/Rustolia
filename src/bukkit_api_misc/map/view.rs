//! `org.bukkit.map.MapView`, `MapCanvas` and `MapRenderer`.
//!
//! The view and canvas types are world/pixel-buffer services; here they are
//! traits so the map API surface is available without a live world.
//! [`MapRenderer`] keeps its own `contextual` flag exactly as in Paper.

use super::cursor::MapCursorCollection;
use super::font::MapFont;
use super::palette::Rgba;

/// `MapView.Scale`: the zoom level of a map, carrying its raw byte value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapViewScale {
    Closest,
    Close,
    Normal,
    Far,
    Farthest,
}

impl MapViewScale {
    /// The raw byte value used by the map protocol.
    pub const fn value(self) -> u8 {
        match self {
            MapViewScale::Closest => 0,
            MapViewScale::Close => 1,
            MapViewScale::Normal => 2,
            MapViewScale::Far => 3,
            MapViewScale::Farthest => 4,
        }
    }

    /// `MapView.Scale.valueOf(byte)`: the scale for `value`, if defined.
    pub const fn from_value(value: u8) -> Option<Self> {
        match value {
            0 => Some(MapViewScale::Closest),
            1 => Some(MapViewScale::Close),
            2 => Some(MapViewScale::Normal),
            3 => Some(MapViewScale::Far),
            4 => Some(MapViewScale::Farthest),
            _ => None,
        }
    }
}

/// A drawing surface for a map, matching the `MapCanvas` interface.
///
/// Implementors back the 128x128 pixel buffer and cursor set. Colour reads and
/// writes use [`Rgba`]; the deprecated byte accessors index the
/// [`super::MapPalette`] table.
pub trait MapCanvas {
    /// The view this canvas belongs to, as an opaque identifier.
    fn map_view_id(&self) -> i32;

    /// The cursor collection currently drawn on the canvas.
    fn cursors(&self) -> &MapCursorCollection;

    /// Replace the cursor collection.
    fn set_cursors(&mut self, cursors: MapCursorCollection);

    /// Set the palette colour of a pixel; `None` clears it to transparent.
    fn set_pixel_color(&mut self, x: usize, y: usize, color: Option<Rgba>);

    /// The palette colour of a pixel, if opaque.
    fn pixel_color(&self, x: usize, y: usize) -> Option<Rgba>;

    /// The unmodified base colour of a pixel.
    fn base_pixel_color(&self, x: usize, y: usize) -> Rgba;

    /// Draw `text` with `font`, anchored at `(x, y)`.
    fn draw_text(&mut self, x: usize, y: usize, font: &MapFont, text: &str);
}

/// A live map view. World-bound behaviour is supplied by the host, so the
/// pure getters/setters and scale handling mirror the Java accessors.
pub trait MapView {
    fn id(&self) -> i32;
    fn is_virtual(&self) -> bool;
    fn scale(&self) -> MapViewScale;
    fn set_scale(&mut self, scale: MapViewScale);
    fn center_x(&self) -> i32;
    fn center_z(&self) -> i32;
    fn set_center_x(&mut self, x: i32);
    fn set_center_z(&mut self, z: i32);
    fn is_tracking_position(&self) -> bool;
    fn set_tracking_position(&mut self, tracking: bool);
    fn is_unlimited_tracking(&self) -> bool;
    fn set_unlimited_tracking(&mut self, unlimited: bool);
    fn is_locked(&self) -> bool;
    fn set_locked(&mut self, locked: bool);
}

/// A renderer attached to a [`MapView`], matching the abstract `MapRenderer`.
///
/// The contextual flag and the `allows_map_unload` default are reproduced; the
/// `initialize`/`render` hooks are trait methods the host implements.
#[derive(Clone, Copy, Debug)]
pub struct MapRenderer {
    contextual: bool,
}

impl MapRenderer {
    /// `new MapRenderer()`.
    pub fn new() -> Self {
        MapRenderer { contextual: false }
    }

    /// `new MapRenderer(boolean)`.
    pub fn with_contextual(contextual: bool) -> Self {
        MapRenderer { contextual }
    }

    /// Whether the renderer receives per-player rendering calls.
    pub const fn is_contextual(&self) -> bool {
        self.contextual
    }

    /// Whether the renderer tolerates map unload; Paper returns `false`.
    pub const fn allows_map_unload(&self) -> bool {
        false
    }
}

impl Default for MapRenderer {
    fn default() -> Self {
        MapRenderer::new()
    }
}
