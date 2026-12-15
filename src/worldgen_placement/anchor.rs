use super::codec::{int_in, invalid, object};
use serde_json::{Value, json};
use std::io;

/// The height range and sea level used during generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerationHeight {
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAnchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
    RelativeToSeaLevel(i32),
}

impl VerticalAnchor {
    pub const MIN_Y: i32 = -2032;
    pub const MAX_Y: i32 = 2031;
    pub const BOTTOM: Self = Self::AboveBottom(0);
    pub const TOP: Self = Self::BelowTop(0);

    /// Resolve with a zero sea level. Use `resolve` when the generator supplies sea level.
    pub const fn resolve_y(self, min_y: i32, height: i32) -> i32 {
        self.resolve(GenerationHeight {
            min_y,
            height,
            sea_level: 0,
        })
    }

    pub const fn resolve(self, context: GenerationHeight) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(offset) => context.min_y.wrapping_add(offset),
            Self::BelowTop(offset) => context
                .height
                .wrapping_sub(1)
                .wrapping_add(context.min_y)
                .wrapping_sub(offset),
            Self::RelativeToSeaLevel(offset) => context.sea_level.wrapping_add(offset),
        }
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        let anchor = |key, variant: fn(i32) -> Self| {
            fields
                .get(key)
                .and_then(|value| int_in(value, Self::MIN_Y, Self::MAX_Y).ok())
                .map(variant)
        };
        let xor = |left: Option<Self>, right: Option<Self>| match (left, right) {
            (Some(_), Some(_)) => None,
            _ => left.or(right),
        };
        // Java uses nested Codec.xor branches, from absolute to sea level.
        xor(
            anchor("absolute", Self::Absolute),
            xor(
                anchor("above_bottom", Self::AboveBottom),
                xor(
                    anchor("below_top", Self::BelowTop),
                    anchor("relative_to_sea_level", Self::RelativeToSeaLevel),
                ),
            ),
        )
        .ok_or_else(|| invalid("expected an unambiguous vertical anchor in dimension Y range"))
    }

    pub fn to_json(self) -> Value {
        match self {
            Self::Absolute(y) => json!({"absolute": y}),
            Self::AboveBottom(offset) => json!({"above_bottom": offset}),
            Self::BelowTop(offset) => json!({"below_top": offset}),
            Self::RelativeToSeaLevel(offset) => json!({"relative_to_sea_level": offset}),
        }
    }
}
