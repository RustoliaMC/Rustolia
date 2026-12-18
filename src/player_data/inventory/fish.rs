//! Bucketable data is carried by the item, including across logout and storage.
use super::*;
use crate::mobs::{Kind, Mob};
use crate::player_data::DYE_COLORS;

const AXOLOTLS: [&str; 5] = ["lucy", "wild", "gold", "cyan", "blue"];
const SIZES: [&str; 3] = ["small", "medium", "large"];
const PATTERNS: [&str; 12] = [
    "kob",
    "sunstreak",
    "snooper",
    "dasher",
    "brinely",
    "spotty",
    "flopper",
    "stripey",
    "glitter",
    "blockfish",
    "betty",
    "clayfish",
];

impl Item {
    pub(crate) const SULFUR_BUCKET: &'static str = "minecraft:sulfur_cube_bucket";
    pub(crate) const BUCKET_DATA: &'static str = "minecraft:bucket_entity_data";
    pub(crate) const AXOLOTL_VARIANT: &'static str = "minecraft:axolotl/variant";
    pub(crate) const SALMON_SIZE: &'static str = "minecraft:salmon/size";
    pub(crate) const TROPICAL_PATTERN: &'static str = "minecraft:tropical_fish/pattern";
    pub(crate) const TROPICAL_BASE: &'static str = "minecraft:tropical_fish/base_color";
    pub(crate) const TROPICAL_COLOR: &'static str = "minecraft:tropical_fish/pattern_color";

    pub(crate) fn fish_kind(&self) -> Option<Kind> {
        match self.id.as_str() {
            "minecraft:cod_bucket" => Some(Kind::Cod),
            "minecraft:axolotl_bucket" => Some(Kind::Axolotl),
            "minecraft:tadpole_bucket" => Some(Kind::Tadpole),
            "minecraft:salmon_bucket" => Some(Kind::Salmon),
            "minecraft:pufferfish_bucket" => Some(Kind::Pufferfish),
            "minecraft:tropical_fish_bucket" => Some(Kind::TropicalFish),
            _ => None,
        }
    }

    // TropicalFish.Pattern's network id packs body type and pattern index.
    // The item codec uses the serialized pattern name instead.
    pub(crate) fn fish_variant(key: &str, id: u32) -> Option<Tag> {
        let name = match key {
            Self::SALMON_SIZE => SIZES.get(id as usize)?,
            Self::AXOLOTL_VARIANT => AXOLOTLS.get(id as usize)?,
            Self::TROPICAL_PATTERN if id & 255 < 2 && id >> 8 < 6 => {
                PATTERNS.get(((id & 1) * 6 + (id >> 8)) as usize)?
            }
            Self::TROPICAL_BASE | Self::TROPICAL_COLOR => DYE_COLORS.get(id as usize)?,
            _ => return None,
        };
        Some(Tag::String((*name).into()))
    }

    pub(crate) fn fish_variant_id(key: &str, tag: &Tag) -> Option<u32> {
        let Tag::String(name) = tag else { return None };
        let names: &[&str] = match key {
            Self::SALMON_SIZE => &SIZES,
            Self::AXOLOTL_VARIANT => &AXOLOTLS,
            Self::TROPICAL_PATTERN => &PATTERNS,
            Self::TROPICAL_BASE | Self::TROPICAL_COLOR => &DYE_COLORS,
            _ => return None,
        };
        let n = names.iter().position(|s| *name == *s)? as u32;
        Some(if key == Self::TROPICAL_PATTERN {
            (n / 6) | ((n % 6) << 8)
        } else {
            n
        })
    }

    pub(crate) fn valid_fish_component(&self, key: &str, tag: &Tag) -> bool {
        let kind = if self.id == Self::SULFUR_BUCKET {
            Kind::SulfurCube
        } else if let Some(kind) = self.fish_kind() {
            kind
        } else {
            return false;
        };
        if key == Self::BUCKET_DATA {
            let Tag::Compound(fields) = tag else {
                return false;
            };
            let size = match fields.get("Size") {
                Some(Tag::Int(n @ 0..=126)) if kind == Kind::SulfurCube => *n + 1,
                _ => 1,
            };
            return fields.iter().all(|(name, value)| {
                match (name.to_string_lossy().as_str(), value) {
                    ("Health", Tag::Float(bits)) => {
                        let health = f32::from_bits(*bits);
                        health > 0. && health <= kind.max_health() * size as f32
                    }
                    (
                        "NoAI"
                        | "Silent"
                        | "NoGravity"
                        | "Glowing"
                        | "Invulnerable"
                        | "PersistenceRequired",
                        Tag::Byte(0 | 1),
                    ) => true,
                    ("Size", Tag::Int(0..=126)) | ("fuse", Tag::Int(-1..)) => {
                        kind == Kind::SulfurCube
                    }
                    ("content", Tag::Compound(raw)) if kind == Kind::SulfurCube => Self::parse(raw)
                        .is_ok_and(|stack| stack.count == 1 && stack.id != Self::SULFUR_BUCKET),
                    ("Age", Tag::Int(age)) if kind == Kind::Tadpole => (0..24000).contains(age),
                    ("Age", Tag::Int(_)) => kind == Kind::Axolotl,
                    ("AgeLocked", Tag::Byte(0 | 1)) => {
                        matches!(kind, Kind::Axolotl | Kind::Tadpole)
                    }
                    ("HuntingCooldown", Tag::Long(ticks)) => kind == Kind::Axolotl && *ticks >= 0,
                    _ => false,
                }
            });
        }
        (match key {
            Self::SALMON_SIZE => kind == Kind::Salmon,
            Self::AXOLOTL_VARIANT => kind == Kind::Axolotl,
            Self::TROPICAL_PATTERN | Self::TROPICAL_BASE | Self::TROPICAL_COLOR => {
                kind == Kind::TropicalFish
            }
            _ => false,
        }) && Self::fish_variant_id(key, tag).is_some()
    }

    pub(crate) fn add_fish_component(&mut self, key: &str, tag: Tag) -> bool {
        if !self.valid_fish_component(key, &tag) {
            return false;
        }
        self.components.insert(key, tag);
        true
    }

    pub(crate) fn filled_fish_bucket(mob: &Mob) -> io::Result<Self> {
        if !mob.kind.fish() && !matches!(mob.kind, Kind::Axolotl | Kind::SulfurCube) {
            return Err(invalid("unsupported bucket entity"));
        }
        let mut item = Self::new(&format!("{}_bucket", mob.kind.id()), 1)?;
        item.set_custom_name(mob.custom_name.as_deref())?;
        let mut data = Compound::new();
        for (key, flag) in [
            ("NoAI", mob.no_ai),
            ("Silent", mob.silent),
            ("NoGravity", mob.no_gravity),
            ("Glowing", mob.glowing_tag),
            ("Invulnerable", mob.invulnerable),
            ("PersistenceRequired", mob.persistent),
        ] {
            if flag {
                data.insert(key, Tag::Byte(1));
            }
        }
        if let Some(cube) = mob.sulfur_cube {
            data.insert("Size", Tag::Int(i32::from(cube.size) - 1));
            data.insert("fuse", Tag::Int(cube.fuse));
            if let Some(stack) = &mob.mouth {
                data.insert("content", stack.compound(None));
            }
        }
        data.insert("Health", Tag::Float(mob.health.to_bits()));
        if matches!(mob.kind, Kind::Axolotl | Kind::Tadpole) {
            data.insert("Age", Tag::Int(mob.age));
            data.insert("AgeLocked", Tag::Byte(mob.age_locked.into()));
            if mob.kind == Kind::Axolotl && mob.fish.hunting > 0 {
                data.insert("HuntingCooldown", Tag::Long(mob.fish.hunting));
            }
        }
        item.components
            .insert(Self::BUCKET_DATA, Tag::Compound(data));
        let mut add = |key: &str, value: u32| -> io::Result<()> {
            let tag =
                Self::fish_variant(key, value).ok_or_else(|| invalid("invalid fish variant"))?;
            item.components.insert(key, tag);
            Ok(())
        };
        match mob.kind {
            Kind::Salmon => add(Self::SALMON_SIZE, u32::from(mob.fish.salmon))?,
            Kind::Axolotl => add(Self::AXOLOTL_VARIANT, u32::from(mob.fish.axolotl))?,
            Kind::TropicalFish => {
                let packed = mob.fish.tropical as u32;
                add(Self::TROPICAL_PATTERN, packed & 65535)?;
                add(Self::TROPICAL_BASE, (packed >> 16) & 255)?;
                add(Self::TROPICAL_COLOR, packed >> 24)?;
            }
            _ => {}
        }
        Ok(item)
    }

    pub(crate) fn restore_fish(&self, mob: &mut Mob) {
        if let Some(cube) = &mut mob.sulfur_cube {
            cube.from_bucket = true;
            cube.size = 2;
            if let Some(Tag::Compound(data)) = self.components.get(Self::BUCKET_DATA) {
                if let Some(Tag::Int(size @ 0..=126)) = data.get("Size") {
                    cube.size = *size as u8 + 1;
                }
                if let Some(Tag::Int(fuse)) = data.get("fuse") {
                    cube.fuse = *fuse;
                }
                if let Some(Tag::Compound(raw)) = data.get("content") {
                    mob.mouth = Self::parse(raw).ok().map(Box::new);
                }
            }
            mob.health = mob.max_health();
        } else {
            mob.fish.from_bucket = true;
        }
        mob.custom_name = self.custom_name();
        if let Some(Tag::Compound(data)) = self.components.get(Self::BUCKET_DATA) {
            if let Some(Tag::Float(bits)) = data.get("Health") {
                mob.health = f32::from_bits(*bits);
            }
            if matches!(mob.kind, Kind::Axolotl | Kind::Tadpole) {
                mob.age = match data.get("Age") {
                    Some(Tag::Int(age)) => *age,
                    _ => 0,
                };
                mob.age_locked = matches!(data.get("AgeLocked"), Some(Tag::Byte(1)));
                mob.fish.hunting = match data.get("HuntingCooldown") {
                    Some(Tag::Long(ticks)) => *ticks,
                    _ => 0,
                };
            }
            mob.no_ai = matches!(data.get("NoAI"), Some(Tag::Byte(1)));
            mob.silent = matches!(data.get("Silent"), Some(Tag::Byte(1)));
            mob.no_gravity = matches!(data.get("NoGravity"), Some(Tag::Byte(1)));
            mob.glowing_tag = matches!(data.get("Glowing"), Some(Tag::Byte(1)));
            mob.invulnerable = matches!(data.get("Invulnerable"), Some(Tag::Byte(1)));
            mob.persistent |= matches!(data.get("PersistenceRequired"), Some(Tag::Byte(1)));
        }
        let value = |key: &str| Self::fish_variant_id(key, self.components.get(key)?);
        if let Some(variant) = value(Self::AXOLOTL_VARIANT) {
            mob.fish.axolotl = variant as u8;
        }
        if let Some(size) = value(Self::SALMON_SIZE) {
            mob.fish.salmon = size as u8;
        }
        for (key, mask, shift) in [
            (Self::TROPICAL_PATTERN, 65535u32, 0),
            (Self::TROPICAL_BASE, 255, 16),
            (Self::TROPICAL_COLOR, 255, 24),
        ] {
            if let Some(id) = value(key) {
                let old = mob.fish.tropical as u32;
                mob.fish.tropical = ((old & !(mask << shift)) | (id << shift)) as i32;
            }
        }
    }
}

#[test]
fn sulfur_bucket_round_trip() -> io::Result<()> {
    let mut cube = Mob::new(1, Kind::SulfurCube, Default::default(), false)?;
    cube.sulfur_cube.as_mut().unwrap().size = 2;
    cube.sulfur_cube.as_mut().unwrap().fuse = 40;
    cube.health = 7.;
    cube.custom_name = Some("Ember".into());
    cube.mouth = Some(Box::new(Item::new("minecraft:magma_block", 1)?));
    let bucket = Item::filled_fish_bucket(&cube)?;
    assert_eq!(bucket.id, Item::SULFUR_BUCKET);
    assert!(bucket.fish_kind().is_none());
    let Tag::Compound(raw) = bucket.compound(None) else {
        unreachable!()
    };
    let saved = Item::parse(&raw)?;
    assert!(saved.valid_fish_component(
        Item::BUCKET_DATA,
        saved.components().get(Item::BUCKET_DATA).unwrap()
    ));
    let mut released = Mob::new(2, Kind::SulfurCube, Default::default(), false)?;
    saved.restore_fish(&mut released);
    let state = released.sulfur_cube.unwrap();
    assert_eq!((state.size, state.fuse, state.from_bucket), (2, 40, true));
    assert_eq!(released.health, cube.health);
    assert_eq!(released.custom_name, cube.custom_name);
    assert_eq!(released.mouth, cube.mouth);
    Ok(())
}
