//! LoomMenu button indices follow each synchronized banner pattern tag in order.
use crate::player_data::{BannerLayer, DYE_COLORS, Item, is_banner};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::collections::{HashMap, HashSet};
use std::io;

const PATTERN: &str = "minecraft:banner_pattern";
const ITEM: &str = "minecraft:item";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patterns {
    ordinary: Vec<String>,
    templates: HashMap<String, Vec<String>>,
    dyes: HashMap<String, &'static str>,
    registered: HashSet<String>,
}

impl Patterns {
    pub fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let tags = registry.selected_tag_ids(|table, tag| match table {
            ITEM => matches!(tag, "minecraft:loom_patterns" | "minecraft:loom_dyes"),
            PATTERN => {
                tag == "minecraft:no_item_required" || tag.starts_with("minecraft:pattern_item/")
            }
            _ => false,
        })?;
        let members = |table: &str, tag: &str| -> io::Result<Vec<String>> {
            tags.get(&(table, tag))
                .into_iter()
                .flatten()
                .map(|&id| {
                    registry
                        .name(table, id)
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("unknown loom tag member"))
                })
                .collect()
        };
        let ordinary = members(PATTERN, "minecraft:no_item_required")?;
        let mut templates = HashMap::new();
        // Items attaches PROVIDES_BANNER_PATTERNS using the item's stem.
        // The actual pattern can have a different name, e.g. field_masoned.
        for item in members(ITEM, "minecraft:loom_patterns")? {
            if let Some(stem) = item
                .strip_prefix("minecraft:")
                .and_then(|s| s.strip_suffix("_banner_pattern"))
            {
                let tag = format!("minecraft:pattern_item/{stem}");
                templates.insert(item, members(PATTERN, &tag)?);
            }
        }
        let tagged = members(ITEM, "minecraft:loom_dyes")?;
        let dyes = DYE_COLORS
            .into_iter()
            .map(|color| (format!("minecraft:{color}_dye"), color))
            .filter(|(id, _)| tagged.contains(id))
            .collect();
        let registered = registry
            .entries(PATTERN)
            .ok_or_else(|| invalid("missing loom pattern registry"))?
            .iter()
            .cloned()
            .collect();
        Ok(Self {
            ordinary,
            templates,
            dyes,
            registered,
        })
    }

    pub fn input_slot(&self, item: &Item) -> Option<usize> {
        if is_banner(&item.id) {
            Some(0)
        } else if self.dyes.contains_key(&item.id) {
            Some(1)
        } else if self.templates.contains_key(&item.id) {
            Some(2)
        } else {
            None
        }
    }

    pub fn options(&self, template: Option<&Item>) -> &[String] {
        match template {
            None => &self.ordinary,
            Some(item) => self.templates.get(&item.id).map_or(&[], Vec::as_slice),
        }
    }

    /// setupResultSlot also accepts a registered pattern selected by a plugin
    /// outside the current buttons. The six-layer check belongs to slotsChanged.
    pub fn result(&self, banner: &Item, dye: &Item, pattern: &str) -> io::Result<Item> {
        if banner.count == 0 || dye.count == 0 || !is_banner(&banner.id) {
            return Err(invalid("invalid loom input"));
        }
        let &color = self
            .dyes
            .get(&dye.id)
            .ok_or_else(|| invalid("invalid loom dye"))?;
        if !self.registered.contains(pattern) {
            return Err(invalid("unknown loom pattern"));
        }
        let mut layers = banner.banner_patterns()?;
        // CraftBukkit truncates the previous layers before adding this one.
        layers.truncate(20);
        layers.push(BannerLayer {
            pattern: pattern.to_owned(),
            color: color.to_owned(),
        });
        let mut result = banner.clone();
        result.count = 1;
        result.set_banner_patterns(&layers)?;
        Ok(result)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn loom_buttons_and_templates_follow_canvas_tags() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let loom = Patterns::load(&registry)?;
    let buttons: Vec<_> = loom
        .options(None)
        .iter()
        .map(|s| registry.id(PATTERN, s).unwrap())
        .collect();
    assert_eq!(
        buttons,
        [
            26, 27, 28, 29, 31, 38, 35, 37, 32, 36, 34, 33, 25, 5, 30, 39, 40, 41, 42, 7, 10, 9, 8,
            3, 23, 19, 17, 20, 18, 1, 14, 15
        ]
    );
    assert_eq!(loom.templates.len(), 10);
    for stem in [
        "flower",
        "creeper",
        "skull",
        "mojang",
        "globe",
        "piglin",
        "flow",
        "guster",
        "field_masoned",
        "bordure_indented",
    ] {
        let template = Item::new(&format!("{stem}_banner_pattern"), 1)?;
        let expected = match stem {
            "field_masoned" => "bricks",
            "bordure_indented" => "curly_border",
            _ => stem,
        };
        assert_eq!(loom.input_slot(&template), Some(2));
        assert_eq!(
            loom.options(Some(&template)),
            [format!("minecraft:{expected}")]
        );
    }
    let mut banner = Item::new("white_banner", 2)?;
    for color in DYE_COLORS.into_iter().cycle().take(22) {
        let dye = Item::new(&format!("{color}_dye"), 1)?;
        assert_eq!(loom.input_slot(&dye), Some(1));
        banner = loom.result(&banner, &dye, &loom.options(None)[0])?;
        assert_eq!(banner.count, 1);
        assert_eq!(banner.banner_patterns()?.last().unwrap().color, color);
    }
    let layers = banner.banner_patterns()?;
    assert_eq!(layers.len(), 21);
    assert_eq!(layers[0].color, "white");
    assert_eq!(layers[19].color, "light_blue");
    assert_eq!(layers[20].color, "lime");
    assert_eq!(loom.input_slot(&Item::new("shield", 1)?), None);
    Ok(())
}
