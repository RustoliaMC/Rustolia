use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use super::{ComponentPatch, ItemStack, Rarity};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ItemId(u16);

#[path = "item_ids.rs"]
mod item_ids;

impl ItemId {
    pub const fn protocol_id(self) -> u16 {
        self.0
    }

    pub fn by_protocol_id(id: i32) -> Option<Self> {
        let index = usize::try_from(id).ok()?;
        Items::all().get(index).map(|item| item.id)
    }

    pub fn by_name(name: &str) -> Option<Self> {
        registry()
            .names
            .get(name.strip_prefix("minecraft:").unwrap_or(name))
            .copied()
    }

    pub fn item(self) -> &'static Item {
        &Items::all()[usize::from(self.0)]
    }
}

#[derive(Debug)]
pub struct Item {
    pub id: ItemId,
    pub name: &'static str,
    pub description_id: &'static str,
    pub behavior: &'static str,
    pub max_stack_size: u8,
    pub max_damage: u16,
    pub rarity: Rarity,
    pub fits_in_container_items: bool,
    pub crafting_remainder: Option<ItemId>,
    pub required_features: &'static str,
    pub block_names: Vec<&'static str>,
    default_patch: ComponentPatch,
    components: BTreeMap<&'static str, &'static str>,
}

impl Item {
    pub const DEFAULT_MAX_STACK_SIZE: u8 = 64;
    pub const ABSOLUTE_MAX_STACK_SIZE: u8 = 99;
    pub const MAX_BAR_WIDTH: u8 = 13;
    pub const USE_DURATION: i32 = 72_000;

    pub fn canonical_name(&self) -> String {
        format!("minecraft:{}", self.name)
    }

    pub fn default_instance(&self) -> ItemStack {
        ItemStack::with_patch(self.id, 1, self.default_patch.clone())
    }

    pub fn component(&self, key: &str) -> Option<&'static str> {
        self.components
            .get(key.strip_prefix("minecraft:").unwrap_or(key))
            .copied()
    }

    pub fn can_fit_inside_container_items(&self) -> bool {
        self.fits_in_container_items
    }

    pub fn is_enabled(&self, mut enabled: impl FnMut(&str) -> bool) -> bool {
        self.required_features
            .split(',')
            .filter(|s| !s.is_empty())
            .all(&mut enabled)
    }
}

pub struct AirItem;

impl AirItem {
    pub fn item() -> &'static Item {
        ItemId::AIR.item()
    }

    pub fn stack() -> ItemStack {
        ItemStack::EMPTY
    }
}

pub struct Items;

impl Items {
    pub fn all() -> &'static [Item] {
        &registry().items
    }

    pub fn by_id(id: i32) -> &'static Item {
        ItemId::by_protocol_id(id).unwrap_or(ItemId::AIR).item()
    }

    pub fn by_block(name: &str) -> &'static Item {
        registry()
            .blocks
            .get(name.strip_prefix("minecraft:").unwrap_or(name))
            .copied()
            .unwrap_or(ItemId::AIR)
            .item()
    }

    pub fn by_name(name: &str) -> Option<&'static Item> {
        ItemId::by_name(name).map(ItemId::item)
    }
}

struct Registry {
    items: Vec<Item>,
    names: HashMap<&'static str, ItemId>,
    blocks: HashMap<&'static str, ItemId>,
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut names = HashMap::new();
        let mut blocks = HashMap::new();
        let items = include_str!("items.tsv")
            .lines()
            .enumerate()
            .map(|(index, line)| {
                // The bundled rows are generated from the bootstrapped built-in registry.
                let mut fields = line.split('\t');
                let id = ItemId(u16::try_from(index).expect("built-in item ID"));
                let name = fields.next().expect("item name");
                names.insert(name, id);

                Item {
                    id,
                    name,
                    behavior: fields.next().expect("item class"),
                    max_stack_size: fields
                        .next()
                        .and_then(|value| value.parse().ok())
                        .expect("maximum stack size"),
                    max_damage: fields
                        .next()
                        .and_then(|value| value.parse().ok())
                        .expect("maximum damage"),
                    rarity: fields.next().and_then(Rarity::by_name).expect("rarity"),
                    fits_in_container_items: fields.next() == Some("1"),
                    description_id: fields.next().expect("description id"),
                    crafting_remainder: fields
                        .next()
                        .and_then(|value| value.parse().ok())
                        .map(ItemId),
                    required_features: fields.next().expect("feature flags"),
                    block_names: fields
                        .next()
                        .expect("block names")
                        .split(',')
                        .filter(|name| !name.is_empty())
                        .inspect(|name| {
                            blocks.insert(*name, id);
                        })
                        .collect(),
                    default_patch: ComponentPatch::from_fields(
                        fields.by_ref().take_while(|field| *field != "-"),
                    ),
                    components: fields
                        .map(|component| component.split_once('=').expect("component entry"))
                        .collect(),
                }
            })
            .collect();
        Registry {
            items,
            names,
            blocks,
        }
    })
}
