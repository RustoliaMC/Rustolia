//! `org.bukkit.map.MapFont`, its `CharacterSprite`, and the built-in
//! `MinecraftFont`.

use std::collections::HashMap;

use super::font_table::{FONT_CHARS, FONT_DATA};

/// The Adventure colour code marker (`ChatColor.COLOR_CHAR`, `'\u{00A7}'`).
pub const COLOR_CHAR: char = '\u{00A7}';

/// The bitmap graphics for one glyph, matching `MapFont.CharacterSprite`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharacterSprite {
    width: usize,
    height: usize,
    data: Vec<bool>,
}

impl CharacterSprite {
    /// Corresponds to `new CharacterSprite(width, height, data)`.
    ///
    /// # Panics
    /// Panics when `data.len() != width * height`, mirroring the Java
    /// `IllegalArgumentException`.
    pub fn new(width: usize, height: usize, data: Vec<bool>) -> Self {
        assert_eq!(
            data.len(),
            width * height,
            "size of data does not match dimensions"
        );
        CharacterSprite {
            width,
            height,
            data,
        }
    }

    /// Whether the pixel at `(row, col)` is solid. Out-of-range reads are
    /// transparent, matching the Java bounds guard.
    pub fn get(&self, row: usize, col: usize) -> bool {
        if row >= self.height || col >= self.width {
            return false;
        }
        self.data[row * self.width + col]
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }
}

/// A bitmap font drawable to a map, matching `MapFont`.
#[derive(Clone, Debug, Default)]
pub struct MapFont {
    chars: HashMap<char, CharacterSprite>,
    height: usize,
    malleable: bool,
}

impl MapFont {
    /// A new, mutable font.
    pub fn new() -> Self {
        MapFont {
            chars: HashMap::new(),
            height: 0,
            malleable: true,
        }
    }

    /// Set the sprite for a character.
    ///
    /// # Panics
    /// Panics when the font is static, matching the Java `IllegalStateException`.
    pub fn set_char(&mut self, ch: char, sprite: CharacterSprite) {
        assert!(self.malleable, "this font is not malleable");
        let height = sprite.height();
        self.chars.insert(ch, sprite);
        if height > self.height {
            self.height = height;
        }
    }

    /// The sprite for `ch`, if any.
    pub fn get_char(&self, ch: char) -> Option<&CharacterSprite> {
        self.chars.get(&ch)
    }

    /// Pixel width of `text` rendered with this font, matching
    /// `MapFont.getWidth`.
    ///
    /// Colour escapes (`\u{00A7}` through the next `;`) are skipped; an
    /// unterminated escape or an undefined character raises `Err`.
    pub fn get_width(&self, text: &str) -> Result<usize, FontWidthError> {
        if !self.is_valid(text) {
            return Err(FontWidthError::InvalidCharacters);
        }
        if text.is_empty() {
            return Ok(0);
        }
        let mut result: usize = 0;
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let ch = chars[i];
            if ch == COLOR_CHAR {
                match chars[i + 1..].iter().position(|c| *c == ';') {
                    Some(offset) => {
                        i = i + 1 + offset;
                        continue;
                    }
                    None => return Err(FontWidthError::UnterminatedColor),
                }
            }
            // isValid guarantees the sprite exists for non-newline characters.
            result += self.chars[&ch].width();
            i += 1;
        }
        // Account for the 1px spacing between rendered glyphs.
        result += chars.len() - 1;
        Ok(result)
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Whether every character in `text` is defined (colour codes and newlines
    /// are always allowed), matching `MapFont.isValid`.
    pub fn is_valid(&self, text: &str) -> bool {
        for ch in text.chars() {
            if ch == COLOR_CHAR || ch == '\n' {
                continue;
            }
            if !self.chars.contains_key(&ch) {
                return false;
            }
        }
        true
    }
}

/// Errors surfaced by [`MapFont::get_width`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontWidthError {
    InvalidCharacters,
    UnterminatedColor,
}

/// The built-in Minecraft map font, matching `MinecraftFont`.
#[derive(Clone, Debug)]
pub struct MinecraftFont {
    font: MapFont,
}

const SPACE_SIZE: usize = 3;

impl Default for MinecraftFont {
    fn default() -> Self {
        Self::new(true)
    }
}

impl MinecraftFont {
    /// Build the built-in font. Passing `malleable = false` matches the default
    /// `MinecraftFont()` constructor that freezes the glyph table.
    pub fn new(malleable: bool) -> Self {
        let mut font = MapFont {
            chars: HashMap::new(),
            height: 0,
            malleable: true,
        };
        for i in 1..FONT_DATA.len() {
            let mut code = i as u16;
            if i >= 32 && i < 32 + FONT_CHARS.len() {
                code = FONT_CHARS[i - 32];
            }
            let ch = char::from_u32(code as u32).unwrap_or('\u{FFFD}');
            if ch == ' ' {
                font.set_char(
                    ch,
                    CharacterSprite::new(SPACE_SIZE, 8, vec![false; SPACE_SIZE * 8]),
                );
                continue;
            }
            let rows = FONT_DATA[i];
            let mut width = 0usize;
            for row in rows {
                for col in 0..8 {
                    if (row & (1 << col)) != 0 && col > width {
                        width = col;
                    }
                }
            }
            width += 1;
            let mut data = vec![false; width * 8];
            for (r, row) in rows.iter().enumerate() {
                for col in 0..width {
                    data[r * width + col] = (row & (1 << col)) != 0;
                }
            }
            font.set_char(ch, CharacterSprite::new(width, 8, data));
        }
        font.malleable = malleable;
        MinecraftFont { font }
    }

    /// The underlying [`MapFont`].
    pub fn as_font(&self) -> &MapFont {
        &self.font
    }

    /// Convenience for the glyph width of a single character, guarding unknown
    /// characters against panics.
    pub fn char_width(&self, ch: char) -> Option<usize> {
        self.font.get_char(ch).map(CharacterSprite::width)
    }

    /// Pixel width of `text`, delegating to [`MapFont::get_width`].
    pub fn get_width(&self, text: &str) -> Result<usize, FontWidthError> {
        self.font.get_width(text)
    }
}
