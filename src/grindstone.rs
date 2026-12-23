//! Vanilla grindstone recipes, curse retention and experience. XP is
//! sampled at the station after a successful result transfer.
use crate::enchantments::{ACTIVE, REGISTRY, STORED};
use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read},
    path::Path,
};

pub const VANILLA_GRINDSTONE: &str = "target/registry/grindstone.json";
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Award {
    half: i32,
}

impl Award {
    pub fn minimum(self) -> i32 {
        self.half
    }
    pub fn maximum(self) -> i32 {
        self.half.saturating_add((self.half - 1).max(0))
    }
    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        if self.half == 0 {
            0
        } else {
            self.half + random.next_bounded(self.half)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grind {
    pub result: Item,
    pub experience: Award,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: u32,
    protocol: u32,
    data_version: u32,
    menu_id: u32,
    rules: Vec<Rule>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    name: String,
    #[serde(rename = "curse")]
    _curse: bool,
    costs: Vec<i32>,
}

#[derive(Debug)]
pub struct Grindstones {
    _validated: (),
}

pub(crate) struct Curses(Vec<u32>);

impl Curses {
    pub(crate) fn read(registry: &RegistrySnapshot) -> io::Result<Self> {
        Ok(Self(
            registry
                .tag_ids(REGISTRY, "minecraft:curse")?
                .unwrap_or_default(),
        ))
    }

    pub(crate) fn contains(&self, registry: &RegistrySnapshot, name: &str) -> bool {
        registry
            .id(REGISTRY, name)
            .is_some_and(|id| self.0.contains(&id))
    }
}

fn has_levels(item: &Item, tag: &str) -> bool {
    matches!(item.components().get(tag),Some(Tag::Compound(levels))if !levels.is_empty())
}

fn enchanted(item: &Item) -> bool {
    has_levels(item, ACTIVE) || has_levels(item, STORED)
}

pub(crate) fn accepts(item: &Item, damageable: bool) -> bool {
    // A custom book with both components has no ordinary player-created
    // equivalent. Avoid conversion of an ambiguous patch into a plain book.
    (damageable && !item.unbreakable() || enchanted(item))
        && !(item.id == "minecraft:enchanted_book" && has_levels(item, ACTIVE))
}

impl Grindstones {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversized grindstone snapshot"));
        }
        let raw: Snapshot =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid grindstone snapshot"))?;
        if raw.format != 1
            || raw.protocol != registry.protocol_version()
            || raw.data_version != registry.data_version()
            || Some(raw.menu_id) != registry.id("minecraft:menu", "minecraft:grindstone")
            || !(1..=64).contains(&raw.rules.len())
            || registry
                .entries(REGISTRY)
                .is_none_or(|v| v.len() < raw.rules.len())
        {
            return Err(invalid("incompatible grindstone snapshot"));
        }
        let mut rules = HashSet::new();
        for rule in raw.rules {
            if registry.id(REGISTRY, &rule.name).is_none()
                || rule.costs.len() != 255
                || rule.costs.iter().any(|&n| !(0..=65535).contains(&n))
                || !rules.insert(rule.name)
            {
                return Err(invalid("invalid grindstone rule"));
            }
        }
        Ok(Self { _validated: () })
    }

    pub fn resolve(
        &self,
        first: Option<&Item>,
        second: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Grind>> {
        let (item, other) = match (first, second) {
            (None, None) => return Ok(None),
            (Some(item), other) => (item, other),
            (None, Some(item)) => (item, None),
        };
        let meta = menu::metadata(registry, item)?;
        if item.count != 1 || !accepts(item, meta.max_damage != 0) {
            return Ok(None);
        }
        let mut result = item.clone();
        if let Some(second) = other {
            let other = menu::metadata(registry, second)?;
            if second.count != 1 || second.id != item.id || !accepts(second, other.max_damage != 0)
            {
                return Ok(None);
            }
            if meta.max_damage == 0 || item.unbreakable() {
                if meta.max_stack_size < 2 || item != second {
                    return Ok(None);
                }
                result.count = 2;
            } else if result.merge_durability(item, second, registry).is_none() {
                return Ok(None);
            }
        } else if !enchanted(item) {
            return Ok(None);
        }
        let tag = if item.id == "minecraft:enchanted_book" {
            STORED
        } else {
            ACTIVE
        };
        let mut retained = Compound::new();
        let mut xp = 0i32;
        let curses = Curses::read(registry)?;
        let definitions = registry.enchantment_definitions()?;
        for source in std::iter::once(item).chain(other) {
            let Some(Tag::Compound(levels)) = source.components().get(tag) else {
                continue;
            };
            for (name, level) in levels.iter() {
                let key = name.to_string_lossy();
                let Tag::Int(n @ 1..=255) = level else {
                    return Err(invalid("invalid enchantment level"));
                };
                if curses.contains(registry, &key) {
                    // If both inputs carry a curse, the first level wins.
                    if retained.get(&key).is_none() {
                        retained.insert(name.clone(), level.clone());
                    }
                } else {
                    let definition = definitions
                        .get(&key)
                        .ok_or_else(|| invalid("unknown grindstone enchantment"))?;
                    xp = xp.wrapping_add(definition.min_cost(*n));
                }
            }
        }
        let penalty = (0..retained.len()).fold(0i32, |p, _| p.saturating_mul(2).saturating_add(1));
        if tag == STORED && retained.is_empty() {
            result.id = "minecraft:book".to_owned();
        }
        result.set_levels(tag, retained);
        result.set_repair_cost(penalty)?;
        Ok(Some(Grind {
            result,
            experience: Award {
                half: (xp / 2 + xp % 2).max(0),
            },
        }))
    }
}

#[cfg(test)]
pub(crate) fn repair_test_registry(curse: u8, cost: i32) -> io::Result<RegistrySnapshot> {
    use crate::protocol::put_string;

    let mut registry = crate::registry::terrain_registry(&[]);
    registry.test_items(&[("minecraft:diamond_sword", 1, 100)]);
    registry.test_table("minecraft:block", &["minecraft:air"]);
    registry.test_table("minecraft:menu", &["minecraft:grindstone"]);
    let names = ["minecraft:sharpness", "minecraft:binding_curse"];
    registry.test_table(REGISTRY, &names);

    let mut data = Vec::new();
    put_string(&mut data, REGISTRY);
    data.push(2);
    for name in names {
        put_string(&mut data, name);
        data.push(1);
        let cost = Tag::Compound(
            [
                ("base", Tag::Int(cost)),
                ("per_level_above_first", Tag::Int(4)),
            ]
            .into_iter()
            .collect(),
        );
        let definition = Tag::Compound(
            [
                ("description", Tag::String("Test enchantment".into())),
                (
                    "supported_items",
                    Tag::String("minecraft:diamond_sword".into()),
                ),
                ("weight", Tag::Int(1)),
                ("max_level", Tag::Int(5)),
                ("min_cost", cost.clone()),
                ("max_cost", cost),
                ("anvil_cost", Tag::Int(1)),
                ("slots", Tag::List(vec![Tag::String("mainhand".into())])),
            ]
            .into_iter()
            .collect(),
        );
        data.extend(crate::nbt::write_network(&definition).map_err(io::Error::other)?);
    }
    registry.test_packet(7, data);
    let mut tags = vec![3];
    for name in ["minecraft:block", "minecraft:item"] {
        put_string(&mut tags, name);
        tags.push(0);
    }
    put_string(&mut tags, REGISTRY);
    tags.push(1);
    put_string(&mut tags, "minecraft:curse");
    tags.extend([1, curse]);
    registry.test_packet(14, tags);
    Ok(registry)
}

#[test]
fn grindstone_uses_active_curse_membership_and_level_cost() -> io::Result<()> {
    let vanilla = repair_test_registry(1, 1)?;
    let changed = repair_test_registry(0, 21)?;
    let snapshot = serde_json::json!({
        "format": 1,
        "protocol": vanilla.protocol_version(),
        "data_version": vanilla.data_version(),
        "menu_id": 0,
        "rules": [
            {"name": "minecraft:sharpness", "curse": false, "costs": vec![1; 255]},
            {"name": "minecraft:binding_curse", "curse": true, "costs": vec![1; 255]}
        ]
    });
    let rules = Grindstones::from_bytes(snapshot.to_string().as_bytes(), &vanilla)?;
    let mut tool = Item::new("diamond_sword", 1)?;
    tool.set_enchantment("sharpness", 3, &vanilla)?;
    tool.set_enchantment("binding_curse", 2, &vanilla)?;

    let original = rules.resolve(Some(&tool), None, &vanilla)?.unwrap();
    assert_eq!(original.result.enchantment("binding_curse"), 2);
    assert_eq!(original.experience.minimum(), 5);
    let updated = rules.resolve(Some(&tool), None, &changed)?.unwrap();
    assert_eq!(updated.result.enchantment("sharpness"), 3);
    assert_eq!(updated.result.enchantment("binding_curse"), 0);
    assert_eq!(updated.result.repair_cost(), 1);
    assert_eq!(
        (updated.experience.minimum(), updated.experience.maximum()),
        (13, 25)
    );
    Ok(())
}
