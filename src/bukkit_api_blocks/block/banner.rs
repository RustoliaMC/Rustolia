//! Banner patterns and their legacy configuration format.
use super::super::material::DyeColor;
use super::{Keyed, NamespacedKey, Registry};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PatternType(NamespacedKey);

impl Keyed for PatternType {
    fn key(&self) -> &NamespacedKey {
        &self.0
    }
}

impl PatternType {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
    }
    pub const BASE: Self = Self(NamespacedKey::minecraft("minecraft:base"));
    pub const BORDER: Self = Self(NamespacedKey::minecraft("minecraft:border"));
    pub const BRICKS: Self = Self(NamespacedKey::minecraft("minecraft:bricks"));
    pub const CIRCLE: Self = Self(NamespacedKey::minecraft("minecraft:circle"));
    pub const CREEPER: Self = Self(NamespacedKey::minecraft("minecraft:creeper"));
    pub const CROSS: Self = Self(NamespacedKey::minecraft("minecraft:cross"));
    pub const CURLY_BORDER: Self = Self(NamespacedKey::minecraft("minecraft:curly_border"));
    pub const DIAGONAL_LEFT: Self = Self(NamespacedKey::minecraft("minecraft:diagonal_left"));
    pub const DIAGONAL_RIGHT: Self = Self(NamespacedKey::minecraft("minecraft:diagonal_right"));
    pub const DIAGONAL_UP_LEFT: Self = Self(NamespacedKey::minecraft("minecraft:diagonal_up_left"));
    pub const DIAGONAL_UP_RIGHT: Self =
        Self(NamespacedKey::minecraft("minecraft:diagonal_up_right"));
    pub const FLOW: Self = Self(NamespacedKey::minecraft("minecraft:flow"));
    pub const FLOWER: Self = Self(NamespacedKey::minecraft("minecraft:flower"));
    pub const GLOBE: Self = Self(NamespacedKey::minecraft("minecraft:globe"));
    pub const GRADIENT: Self = Self(NamespacedKey::minecraft("minecraft:gradient"));
    pub const GRADIENT_UP: Self = Self(NamespacedKey::minecraft("minecraft:gradient_up"));
    pub const GUSTER: Self = Self(NamespacedKey::minecraft("minecraft:guster"));
    pub const HALF_HORIZONTAL: Self = Self(NamespacedKey::minecraft("minecraft:half_horizontal"));
    pub const HALF_HORIZONTAL_BOTTOM: Self =
        Self(NamespacedKey::minecraft("minecraft:half_horizontal_bottom"));
    pub const HALF_VERTICAL: Self = Self(NamespacedKey::minecraft("minecraft:half_vertical"));
    pub const HALF_VERTICAL_RIGHT: Self =
        Self(NamespacedKey::minecraft("minecraft:half_vertical_right"));
    pub const MOJANG: Self = Self(NamespacedKey::minecraft("minecraft:mojang"));
    pub const PIGLIN: Self = Self(NamespacedKey::minecraft("minecraft:piglin"));
    pub const RHOMBUS: Self = Self(NamespacedKey::minecraft("minecraft:rhombus"));
    pub const SKULL: Self = Self(NamespacedKey::minecraft("minecraft:skull"));
    pub const SMALL_STRIPES: Self = Self(NamespacedKey::minecraft("minecraft:small_stripes"));
    pub const SQUARE_BOTTOM_LEFT: Self =
        Self(NamespacedKey::minecraft("minecraft:square_bottom_left"));
    pub const SQUARE_BOTTOM_RIGHT: Self =
        Self(NamespacedKey::minecraft("minecraft:square_bottom_right"));
    pub const SQUARE_TOP_LEFT: Self = Self(NamespacedKey::minecraft("minecraft:square_top_left"));
    pub const SQUARE_TOP_RIGHT: Self = Self(NamespacedKey::minecraft("minecraft:square_top_right"));
    pub const STRAIGHT_CROSS: Self = Self(NamespacedKey::minecraft("minecraft:straight_cross"));
    pub const STRIPE_BOTTOM: Self = Self(NamespacedKey::minecraft("minecraft:stripe_bottom"));
    pub const STRIPE_CENTER: Self = Self(NamespacedKey::minecraft("minecraft:stripe_center"));
    pub const STRIPE_DOWNLEFT: Self = Self(NamespacedKey::minecraft("minecraft:stripe_downleft"));
    pub const STRIPE_DOWNRIGHT: Self = Self(NamespacedKey::minecraft("minecraft:stripe_downright"));
    pub const STRIPE_LEFT: Self = Self(NamespacedKey::minecraft("minecraft:stripe_left"));
    pub const STRIPE_MIDDLE: Self = Self(NamespacedKey::minecraft("minecraft:stripe_middle"));
    pub const STRIPE_RIGHT: Self = Self(NamespacedKey::minecraft("minecraft:stripe_right"));
    pub const STRIPE_TOP: Self = Self(NamespacedKey::minecraft("minecraft:stripe_top"));
    pub const TRIANGLE_BOTTOM: Self = Self(NamespacedKey::minecraft("minecraft:triangle_bottom"));
    pub const TRIANGLE_TOP: Self = Self(NamespacedKey::minecraft("minecraft:triangle_top"));
    pub const TRIANGLES_BOTTOM: Self = Self(NamespacedKey::minecraft("minecraft:triangles_bottom"));
    pub const TRIANGLES_TOP: Self = Self(NamespacedKey::minecraft("minecraft:triangles_top"));
    const BUILT_INS: &'static [(Self, &'static str)] = &[
        (Self::BASE, "b"),
        (Self::BORDER, "bo"),
        (Self::BRICKS, "bri"),
        (Self::CIRCLE, "mc"),
        (Self::CREEPER, "cre"),
        (Self::CROSS, "cr"),
        (Self::CURLY_BORDER, "cbo"),
        (Self::DIAGONAL_LEFT, "ld"),
        (Self::DIAGONAL_RIGHT, "rud"),
        (Self::DIAGONAL_UP_LEFT, "lud"),
        (Self::DIAGONAL_UP_RIGHT, "rd"),
        (Self::FLOW, "flw"),
        (Self::FLOWER, "flo"),
        (Self::GLOBE, "glb"),
        (Self::GRADIENT, "gra"),
        (Self::GRADIENT_UP, "gru"),
        (Self::GUSTER, "gus"),
        (Self::HALF_HORIZONTAL, "hh"),
        (Self::HALF_HORIZONTAL_BOTTOM, "hhb"),
        (Self::HALF_VERTICAL, "vh"),
        (Self::HALF_VERTICAL_RIGHT, "vhr"),
        (Self::MOJANG, "moj"),
        (Self::PIGLIN, "pig"),
        (Self::RHOMBUS, "mr"),
        (Self::SKULL, "sku"),
        (Self::SMALL_STRIPES, "ss"),
        (Self::SQUARE_BOTTOM_LEFT, "bl"),
        (Self::SQUARE_BOTTOM_RIGHT, "br"),
        (Self::SQUARE_TOP_LEFT, "tl"),
        (Self::SQUARE_TOP_RIGHT, "tr"),
        (Self::STRAIGHT_CROSS, "sc"),
        (Self::STRIPE_BOTTOM, "bs"),
        (Self::STRIPE_CENTER, "cs"),
        (Self::STRIPE_DOWNLEFT, "dls"),
        (Self::STRIPE_DOWNRIGHT, "drs"),
        (Self::STRIPE_LEFT, "ls"),
        (Self::STRIPE_MIDDLE, "ms"),
        (Self::STRIPE_RIGHT, "rs"),
        (Self::STRIPE_TOP, "ts"),
        (Self::TRIANGLE_BOTTOM, "bt"),
        (Self::TRIANGLE_TOP, "tt"),
        (Self::TRIANGLES_BOTTOM, "bts"),
        (Self::TRIANGLES_TOP, "tts"),
    ];
    pub fn vanilla_registry() -> Registry<Self> {
        Self::BUILT_INS
            .iter()
            .map(|(pattern, _)| pattern.clone())
            .collect()
    }
    pub fn name(&self) -> std::borrow::Cow<'_, str> {
        self.0.legacy_enum_name()
    }
    pub fn identifier(&self) -> &str {
        Self::BUILT_INS
            .iter()
            .find_map(|(pattern, short)| (pattern == self).then_some(*short))
            .unwrap_or_else(|| self.0.as_str())
    }
    pub fn by_identifier<'a>(identifier: &str, registry: &'a Registry<Self>) -> Option<&'a Self> {
        registry
            .values()
            .find(|pattern| pattern.identifier() == identifier)
    }
    pub fn value_of<'a>(name: &str, registry: &'a Registry<Self>) -> Option<&'a Self> {
        registry.get(&name.to_ascii_lowercase().parse().ok()?)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Pattern {
    pub color: DyeColor,
    pub pattern: PatternType,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatternError {
    MissingColor,
    MissingPattern,
    UnknownColor,
    UnknownPattern,
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::MissingColor => "missing pattern color",
            Self::MissingPattern => "missing pattern type",
            Self::UnknownColor => "unknown pattern color",
            Self::UnknownPattern => "unknown pattern type",
        };
        f.write_str(message)
    }
}
impl std::error::Error for PatternError {}

impl Pattern {
    pub fn new(color: DyeColor, pattern: PatternType) -> Self {
        Self { color, pattern }
    }
    pub fn serialize(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("color".into(), self.color.name().into()),
            ("pattern".into(), self.pattern.key().to_string()),
        ])
    }
    pub fn deserialize(
        map: &BTreeMap<String, String>,
        registry: &Registry<PatternType>,
    ) -> Result<Self, PatternError> {
        let color = map.get("color").ok_or(PatternError::MissingColor)?;
        let color = DyeColor::from_legacy_name(color).ok_or(PatternError::UnknownColor)?;
        let value = map.get("pattern").ok_or(PatternError::MissingPattern)?;
        let pattern = PatternType::by_identifier(value, registry)
            .or_else(|| registry.get(&value.parse().ok()?))
            .ok_or(PatternError::UnknownPattern)?;
        Ok(Self::new(color, pattern.clone()))
    }
}
