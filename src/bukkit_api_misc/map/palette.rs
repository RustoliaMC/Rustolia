//! `org.bukkit.map.MapPalette` colour tables and nearest-colour matching.

use super::palette_table::MAP_COLORS;

/// An RGBA colour, standing in for `java.awt.Color` in the map palette.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    /// Opaque colour from 24-bit RGB, matching `new Color(int)`.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Rgba { r, g, b, a: 255 }
    }
}

/// Magic-value constants from `MapPalette`.
pub mod magic {
    pub const TRANSPARENT: i8 = 0;
    pub const LIGHT_GREEN: i8 = 4;
    pub const LIGHT_BROWN: i8 = 8;
    pub const GRAY_1: i8 = 12;
    pub const RED: i8 = 16;
    pub const PALE_BLUE: i8 = 20;
    pub const GRAY_2: i8 = 24;
    pub const DARK_GREEN: i8 = 28;
    pub const WHITE: i8 = 32;
    pub const LIGHT_GRAY: i8 = 36;
    pub const BROWN: i8 = 40;
    pub const DARK_GRAY: i8 = 44;
    pub const BLUE: i8 = 48;
    pub const DARK_BROWN: i8 = 52;
}

/// Namespace for the static `MapPalette` helpers.
pub struct MapPalette;

impl MapPalette {
    /// Number of palette entries. Minecraft maps use 248 colours.
    pub const COLORS: usize = 248;

    fn distance(c1: &Rgba, c2: &Rgba) -> i64 {
        // Paper's integer distance: weights are 512x the original to avoid
        // floating point, and the sum replaces the mean for the same reason.
        let rsum = c1.r as i64 + c2.r as i64;
        let r = c1.r as i64 - c2.r as i64;
        let g = c1.g as i64 - c2.g as i64;
        let b = c1.b as i64 - c2.b as i64;
        let weight_r = 1024 + rsum;
        let weight_g = 2048;
        let weight_b = 1024 + (255 * 2 - rsum);
        weight_r * r * r + weight_g * g * g + weight_b * b * b
    }

    /// Index of the closest palette entry to `color`, matching
    /// `MapPalette.matchColor`. Transparent inputs (alpha < 128) yield `0`.
    pub fn match_color(color: &Rgba) -> i8 {
        if color.a < 128 {
            return 0;
        }
        let mut index = 0usize;
        let mut best: Option<i64> = None;
        for (i, candidate) in MAP_COLORS.iter().enumerate().skip(4) {
            let distance = Self::distance(color, candidate);
            let take = match best {
                None => true,
                Some(value) => distance < value,
            };
            if take {
                best = Some(distance);
                index = i;
            }
        }
        // Wrap values above 127 into the signed byte range Paper uses.
        if index < 128 {
            index as i8
        } else {
            (-129 + (index as i16 - 127)) as i8
        }
    }

    /// The palette colour stored at `index`, matching `MapPalette.getColor`.
    pub fn get_color(index: i8) -> Rgba {
        let slot = if index >= 0 {
            index as usize
        } else {
            (index as i32 + 256) as usize
        };
        MAP_COLORS[slot]
    }

    /// The nearest palette colour to `color`, matching
    /// `MapPalette.getNearestColor`.
    pub fn nearest_color(color: &Rgba) -> Rgba {
        Self::get_color(Self::match_color(color))
    }
}
