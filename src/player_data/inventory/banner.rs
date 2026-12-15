//! BannerPatternLayers.CODEC stores an ordered list of pattern holders and dyes.
use super::{Compound, Item, Tag, invalid, string, valid_identifier};
use std::io;

pub(crate) const BANNER_PATTERNS: &str = "minecraft:banner_patterns";
pub(crate) const BASE_COLOR: &str = "minecraft:base_color";

// DyeColor.getId() order, also used by the component's stream codec.
pub(crate) const DYE_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub(crate) fn is_banner(id: &str) -> bool {
    id.strip_prefix("minecraft:")
        .and_then(|name| name.strip_suffix("_banner"))
        .is_some_and(|color| DYE_COLORS.contains(&color))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BannerLayer {
    /// Namespaced registry key. Inline banner pattern definitions are unsupported.
    pub pattern: String,
    /// Serialized DyeColor name.
    pub color: String,
}

impl BannerLayer {
    fn valid(&self) -> bool {
        self.pattern.len() <= usize::from(u16::MAX)
            && self
                .pattern
                .split_once(':')
                .is_some_and(|(ns, path)| valid_identifier(ns, path))
            && DYE_COLORS.contains(&self.color.as_str())
    }

    pub(crate) fn parse(tag: &Tag) -> io::Result<Self> {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid banner pattern layer"));
        };
        let layer = Self {
            pattern: string(fields, "pattern")?.ok_or_else(|| invalid("missing banner pattern"))?,
            color: string(fields, "color")?.ok_or_else(|| invalid("missing banner color"))?,
        };
        if fields.len() != 2 || !layer.valid() {
            return Err(invalid("unsupported banner pattern layer"));
        }
        Ok(layer)
    }

    pub(crate) fn to_tag(&self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("pattern", Tag::String(self.pattern.as_str().into()));
        fields.insert("color", Tag::String(self.color.as_str().into()));
        Tag::Compound(fields)
    }
}

impl Item {
    /// A shield has no base color until decorated. Even white is an explicit
    /// component. A banner derives its base color from its item ID instead.
    pub fn base_color(&self) -> io::Result<Option<String>> {
        if ["!minecraft:base_color", "base_color", "!base_color"]
            .iter()
            .any(|key| self.components.get(key).is_some())
        {
            return Err(invalid("unsupported base color component key"));
        }
        let Some(color) = string(&self.components, BASE_COLOR)? else {
            return Ok(None);
        };
        if self.id != "minecraft:shield" || !DYE_COLORS.contains(&color.as_str()) {
            return Err(invalid("unsupported shield base color"));
        }
        Ok(Some(color))
    }

    pub fn set_base_color(&mut self, color: Option<&str>) -> io::Result<()> {
        if self.id != "minecraft:shield" || color.is_some_and(|c| !DYE_COLORS.contains(&c)) {
            return Err(invalid("invalid shield base color"));
        }
        self.base_color()?;
        if let Some(color) = color {
            self.components
                .insert(BASE_COLOR, Tag::String(color.into()));
        } else {
            self.components.remove(BASE_COLOR);
        }
        Ok(())
    }

    fn has_banner_default(&self) -> bool {
        self.id == "minecraft:shield" || is_banner(&self.id)
    }

    fn conflicting_pattern_key(&self) -> bool {
        [
            "!minecraft:banner_patterns",
            "banner_patterns",
            "!banner_patterns",
        ]
        .iter()
        .any(|key| self.components.get(key).is_some())
    }

    // PatchedDataComponentMap.fromPatch drops values equal to the prototype.
    pub(super) fn normalize_banner_default(&mut self) {
        if matches!(self.components.get(BANNER_PATTERNS), Some(Tag::List(layers)) if layers.is_empty())
            && self.has_banner_default()
            && !self.conflicting_pattern_key()
        {
            self.components.remove(BANNER_PATTERNS);
        }
    }

    /// Registry membership is checked at the menu boundary, where the world's
    /// registry is available. An unsupported patch remains readable as raw NBT.
    pub fn banner_patterns(&self) -> io::Result<Vec<BannerLayer>> {
        if self.conflicting_pattern_key() {
            return Err(invalid("unsupported banner component key"));
        }
        match self.components.get(BANNER_PATTERNS) {
            None => Ok(Vec::new()),
            Some(Tag::List(layers)) if self.has_banner_default() => {
                layers.iter().map(BannerLayer::parse).collect()
            }
            _ => Err(invalid("unsupported banner pattern component")),
        }
    }

    /// Validate both versions before editing. Washing the last layer restores
    /// BannerPatternLayers.EMPTY and removes just this component from the patch.
    pub fn set_banner_patterns(&mut self, layers: &[BannerLayer]) -> io::Result<()> {
        if !self.has_banner_default()
            || i32::try_from(layers.len()).is_err()
            || !layers.iter().all(BannerLayer::valid)
        {
            return Err(invalid("invalid banner patterns"));
        }
        self.banner_patterns()?;
        if layers.is_empty() {
            self.components.remove(BANNER_PATTERNS);
        } else {
            let entries = layers.iter().map(BannerLayer::to_tag).collect();
            self.components.insert(BANNER_PATTERNS, Tag::List(entries));
        }
        Ok(())
    }
}

#[test]
fn shield_base_color_preserves_patterns_and_explicit_white() -> io::Result<()> {
    let mut shield = Item::new("shield", 1)?;
    shield.set_damage(8)?;
    shield.set_banner_patterns(&[BannerLayer {
        pattern: "minecraft:cross".into(),
        color: "black".into(),
    }])?;
    let original = shield.clone();
    assert_eq!(shield.base_color()?, None);
    for color in DYE_COLORS {
        shield.set_base_color(Some(color))?;
        let Tag::Compound(fields) = shield.compound(None) else {
            unreachable!()
        };
        let loaded = Item::parse(&fields)?;
        assert_eq!(loaded.base_color()?.as_deref(), Some(color));
        assert_eq!(loaded, shield);
    }
    shield.set_base_color(None)?;
    assert_eq!(shield, original);
    assert!(shield.set_base_color(Some("minecraft:red")).is_err());
    assert_eq!(shield, original);
    assert!(
        Item::new("red_banner", 1)?
            .set_base_color(Some("red"))
            .is_err()
    );
    shield.components.insert(BASE_COLOR, Tag::Int(0));
    let malformed = shield.clone();
    assert!(shield.base_color().is_err());
    assert!(shield.set_base_color(None).is_err());
    assert_eq!(shield, malformed);
    Ok(())
}

#[test]
fn banner_pattern_order_defaults_and_unsupported_layers() -> io::Result<()> {
    use crate::nbt;

    let mut item = Item::new("white_banner", 2)?;
    item.set_custom_name(Some("Signal"))?;
    let plain = item.clone();
    let mut layers = vec![
        BannerLayer {
            pattern: "minecraft:stripe_bottom".into(),
            color: "light_blue".into(),
        },
        BannerLayer {
            pattern: "minecraft:creeper".into(),
            color: "red".into(),
        },
    ];
    item.set_banner_patterns(&layers)?;
    let Tag::Compound(saved) = item.compound(None) else {
        unreachable!()
    };
    let raw = nbt::write_file(&saved).map_err(io::Error::other)?;
    let fields = nbt::read_file(&raw, nbt::Limits::default()).map_err(io::Error::other)?;
    let mut loaded = Item::parse(&fields)?;
    assert_eq!(loaded.banner_patterns()?, layers);
    layers.pop();
    loaded.set_banner_patterns(&layers)?;
    assert_eq!(loaded.banner_patterns()?, layers);
    loaded.set_banner_patterns(&[])?;
    assert_eq!(loaded, plain);
    loaded.components.insert(BANNER_PATTERNS, Tag::List(vec![]));
    let Tag::Compound(explicit) = loaded.compound(None) else {
        unreachable!()
    };
    assert_eq!(Item::parse(&explicit)?, plain);

    let mut shield = Item::new("shield", 1)?;
    shield.set_banner_patterns(&layers)?;
    shield.set_banner_patterns(&[])?;
    assert!(!shield.has_components());
    assert!(Item::new("stone", 1)?.set_banner_patterns(&layers).is_err());
    layers[0].color = "unknown".into();
    assert!(item.set_banner_patterns(&layers).is_err());
    layers[0].color = "red".into();
    layers[0].pattern = "invalid:key:extra".into();
    assert!(item.set_banner_patterns(&layers).is_err());
    assert_eq!(item.compound(None), Tag::Compound(saved));
    let Some(Tag::List(entries)) = item.components.get_mut(BANNER_PATTERNS) else {
        unreachable!()
    };
    let Tag::Compound(first) = &mut entries[0] else {
        unreachable!()
    };
    first.insert("pattern", Tag::Compound(Compound::new()));
    let unsupported = item.clone();
    assert!(item.banner_patterns().is_err());
    assert!(item.set_banner_patterns(&[]).is_err());
    assert_eq!(item, unsupported);
    Ok(())
}
