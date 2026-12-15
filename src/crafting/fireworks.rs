//! Persistent patches for the pinned FireworkExplosion and Fireworks codecs.
//! Decode only the canonical form so edits cannot erase opaque fields.
use crate::nbt::{Compound, Limits, Tag};

pub const STAR: &str = "minecraft:firework_star";
pub const ROCKET: &str = "minecraft:firework_rocket";
pub const EXPLOSION: &str = "minecraft:firework_explosion";
pub const FIREWORKS: &str = "minecraft:fireworks";
pub const MAX_EXPLOSIONS: usize = 256;
pub const SHAPES: [&str; 5] = ["small_ball", "large_ball", "star", "creeper", "burst"];

pub fn shape_id(name: &str) -> Option<u8> {
    SHAPES.iter().position(|&s| s == name).map(|i| i as u8)
}

// DyeColor.getFireworkColor, distinct from the diffuse colors for armor.
pub fn dye_color(item: &str) -> Option<i32> {
    Some(match item {
        "minecraft:white_dye" => 15790320,
        "minecraft:orange_dye" => 15435844,
        "minecraft:magenta_dye" => 12801229,
        "minecraft:light_blue_dye" => 6719955,
        "minecraft:yellow_dye" => 14602026,
        "minecraft:lime_dye" => 4312372,
        "minecraft:pink_dye" => 14188952,
        "minecraft:gray_dye" => 4408131,
        "minecraft:light_gray_dye" => 11250603,
        "minecraft:cyan_dye" => 2651799,
        "minecraft:purple_dye" => 8073150,
        "minecraft:blue_dye" => 2437522,
        "minecraft:brown_dye" => 5320730,
        "minecraft:green_dye" => 3887386,
        "minecraft:red_dye" => 11743532,
        "minecraft:black_dye" => 1973019,
        _ => return None,
    })
}

/// Java's color lists have no recipe-specific cap. Bound conversion by
/// the NBT reader's quota across all colors in one component. Each color
/// costs 12 bytes for its IntTag and four for the containing list entry.
pub fn color_budget() -> usize {
    let limits = Limits::default();
    limits.max_tags.min((limits.max_bytes / 16) as usize)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explosion {
    pub shape: u8,
    pub colors: Vec<i32>,
    pub fade_colors: Vec<i32>,
    pub has_trail: bool,
    pub has_twinkle: bool,
}

impl Explosion {
    pub fn parse(tag: &Tag) -> Option<Self> {
        Self::read(tag, &mut color_budget())
    }

    fn read(tag: &Tag, left: &mut usize) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let Tag::String(name) = fields.get("shape")? else {
            return None;
        };
        let mut result = Self {
            shape: shape_id(&name.to_string_lossy())?,
            ..Default::default()
        };
        for (key, value) in fields.iter() {
            match (key.to_string_lossy().as_str(), value) {
                ("shape", _) => {}
                ("has_trail", Tag::Byte(1)) => result.has_trail = true,
                ("has_twinkle", Tag::Byte(1)) => result.has_twinkle = true,
                ("colors" | "fade_colors", Tag::List(colors)) if !colors.is_empty() => {
                    *left = left.checked_sub(colors.len())?;
                    let target = if *key == "colors" {
                        &mut result.colors
                    } else {
                        &mut result.fade_colors
                    };
                    target.reserve_exact(colors.len());
                    for color in colors {
                        let Tag::Int(rgb) = color else { return None };
                        target.push(*rgb);
                    }
                }
                _ => return None,
            }
        }
        Some(result)
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        self.write(&mut color_budget())
    }

    fn write(&self, left: &mut usize) -> Option<Tag> {
        let name = *SHAPES.get(self.shape as usize)?;
        let mut fields = Compound::new();
        fields.insert("shape", Tag::String(name.into()));
        // Codec.INT.listOf uses ListTag through NbtOps.createList.
        for (key, colors) in [("colors", &self.colors), ("fade_colors", &self.fade_colors)] {
            if !colors.is_empty() {
                *left = left.checked_sub(colors.len())?;
                fields.insert(
                    key,
                    Tag::List(colors.iter().copied().map(Tag::Int).collect()),
                );
            }
        }
        if self.has_trail {
            fields.insert("has_trail", Tag::Byte(1));
        }
        if self.has_twinkle {
            fields.insert("has_twinkle", Tag::Byte(1));
        }
        Some(Tag::Compound(fields))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fireworks {
    pub flight_duration: u8,
    pub explosions: Vec<Explosion>,
}

impl Fireworks {
    // The Fireworks codec defaults to zero. Items.FIREWORK_ROCKET supplies
    // flight one with no explosions, so that value has no component patch.
    pub fn is_rocket_default(&self) -> bool {
        self.flight_duration == 1 && self.explosions.is_empty()
    }

    pub fn parse(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let mut result = Self::default();
        for (key, value) in fields.iter() {
            match (key.to_string_lossy().as_str(), value) {
                ("flight_duration", &Tag::Byte(n)) if n != 0 => result.flight_duration = n as u8,
                ("explosions", Tag::List(entries))
                    if (1..=MAX_EXPLOSIONS).contains(&entries.len()) =>
                {
                    let mut left = color_budget();
                    result.explosions = entries
                        .iter()
                        .map(|e| Explosion::read(e, &mut left))
                        .collect::<Option<_>>()?;
                }
                _ => return None,
            }
        }
        (!result.is_rocket_default()).then_some(result)
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        if self.explosions.len() > MAX_EXPLOSIONS || self.is_rocket_default() {
            return None;
        }
        let mut fields = Compound::new();
        if self.flight_duration != 0 {
            fields.insert("flight_duration", Tag::Byte(self.flight_duration as i8));
        }
        if !self.explosions.is_empty() {
            let mut left = color_budget();
            let entries = self
                .explosions
                .iter()
                .map(|e| e.write(&mut left))
                .collect::<Option<_>>()?;
            fields.insert("explosions", Tag::List(entries));
        }
        Some(Tag::Compound(fields))
    }
}

#[test]
fn firework_saved_patches_distinguish_omission_from_invalid_data() {
    use crate::player_data::Item;
    let Tag::Compound(star) = Explosion::default().to_nbt().unwrap() else {
        unreachable!()
    };
    assert_eq!(star.len(), 1);
    assert_eq!(star.get("shape"), Some(&Tag::String("small_ball".into())));
    for (key, tag) in [
        ("shape", Tag::String("unknown".into())),
        ("colors", Tag::IntArray(vec![123])),
        ("fade_colors", Tag::List(vec![])),
        ("has_trail", Tag::Byte(0)),
        ("custom", Tag::Int(1)),
    ] {
        let mut fields = star.clone();
        fields.insert(key, tag);
        assert!(Explosion::parse(&Tag::Compound(fields)).is_none());
    }
    let mut item = Item::new(ROCKET, 1).unwrap();
    let mut value = Fireworks::default();
    item.set_fireworks(&value).unwrap();
    assert_eq!(
        item.components().get(FIREWORKS),
        Some(&Tag::Compound(Compound::new()))
    );
    value.flight_duration = 1;
    item.set_fireworks(&value).unwrap();
    assert!(!item.has_components());
    value.flight_duration = 255;
    value
        .explosions
        .resize(MAX_EXPLOSIONS, Explosion::default());
    item.set_fireworks(&value).unwrap();
    let saved = item.clone();
    assert_eq!(
        Fireworks::parse(item.components().get(FIREWORKS).unwrap()),
        Some(value.clone())
    );
    value.explosions.push(Explosion::default());
    assert!(item.set_fireworks(&value).is_err());
    assert_eq!(item, saved);
}
