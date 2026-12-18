//! `org.bukkit.map.MapCursor` and `MapCursorCollection`.

/// A map cursor decoration kind, corresponding to `MapCursor.Type`.
///
/// Paper models the type as an open registry keyed by a raw byte id; the API jar
/// does not enumerate the concrete ids, so the raw value is preserved verbatim
/// and always accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapCursorType(pub u8);

impl MapCursorType {
    /// Corresponds to `MapCursor.Type.byValue`.
    pub const fn by_value(value: u8) -> Self {
        MapCursorType(value)
    }

    /// Corresponds to `MapCursor.getRawType`.
    pub const fn value(self) -> u8 {
        self.0
    }
}

/// A single marker drawn on a [`super::MapCanvas`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MapCursor {
    x: i8,
    y: i8,
    direction: u8,
    visible: bool,
    caption: Option<String>,
    cursor_type: MapCursorType,
}

impl MapCursor {
    /// Corresponds to `new MapCursor(byte, byte, byte, Type, boolean)`.
    pub fn new(x: i8, y: i8, direction: u8, cursor_type: MapCursorType, visible: bool) -> Self {
        MapCursor {
            x,
            y,
            direction: Self::checked_direction(direction),
            visible,
            caption: None,
            cursor_type,
        }
    }

    fn checked_direction(direction: u8) -> u8 {
        assert!(
            direction <= 15,
            "direction must be between 0 and 15 but is {direction}"
        );
        direction
    }

    pub fn x(&self) -> i8 {
        self.x
    }

    pub fn y(&self) -> i8 {
        self.y
    }

    pub fn direction(&self) -> u8 {
        self.direction
    }

    pub fn cursor_type(&self) -> MapCursorType {
        self.cursor_type
    }

    pub fn raw_type(&self) -> u8 {
        self.cursor_type.value()
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn caption(&self) -> Option<&str> {
        self.caption.as_deref()
    }

    pub fn set_x(&mut self, x: i8) {
        self.x = x;
    }

    pub fn set_y(&mut self, y: i8) {
        self.y = y;
    }

    pub fn set_direction(&mut self, direction: u8) {
        self.direction = Self::checked_direction(direction);
    }

    pub fn set_type(&mut self, cursor_type: MapCursorType) {
        self.cursor_type = cursor_type;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn set_caption(&mut self, caption: Option<String>) {
        self.caption = caption;
    }
}

/// An ordered, mutable collection of [`MapCursor`] values.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MapCursorCollection {
    cursors: Vec<MapCursor>,
}

impl MapCursorCollection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(&self) -> usize {
        self.cursors.len()
    }

    pub fn get_cursor(&self, index: usize) -> &MapCursor {
        &self.cursors[index]
    }

    pub fn remove_cursor(&mut self, index: usize) -> MapCursor {
        self.cursors.remove(index)
    }

    pub fn add_cursor(&mut self, cursor: MapCursor) {
        self.cursors.push(cursor);
    }
}
