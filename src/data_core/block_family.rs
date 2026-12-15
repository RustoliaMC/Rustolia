use serde::Deserialize;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    io,
    sync::LazyLock,
};

use super::{Identifier, invalid};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Variant {
    Button,
    Carpet,
    Chiseled,
    Cracked,
    Cut,
    Door,
    CustomFence,
    Fence,
    CustomFenceGate,
    FenceGate,
    CustomHangingSign,
    HangingSign,
    Log,
    StrippedLog,
    Mosaic,
    Sign,
    Slab,
    Stairs,
    PressurePlate,
    Polished,
    Trapdoor,
    Wall,
    WallSign,
    CustomWallHangingSign,
    WallHangingSign,
    Bricks,
    Cobbled,
    Tiles,
    Pillar,
}

impl Variant {
    pub const fn recipe_group(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Carpet => "carpet",
            Self::Chiseled => "chiseled",
            Self::Cracked => "cracked",
            Self::Cut => "cut",
            Self::Door => "door",
            Self::CustomFence | Self::Fence => "fence",
            Self::CustomFenceGate | Self::FenceGate => "fence_gate",
            Self::CustomHangingSign | Self::HangingSign => "hanging_sign",
            Self::Log => "log",
            Self::StrippedLog => "stripped_log",
            Self::Mosaic => "mosaic",
            Self::Sign => "sign",
            Self::Slab => "slab",
            Self::Stairs => "stairs",
            Self::PressurePlate => "pressure_plate",
            Self::Polished => "polished",
            Self::Trapdoor => "trapdoor",
            Self::Wall => "wall",
            Self::WallSign => "wall_sign",
            Self::CustomWallHangingSign | Self::WallHangingSign => "wall_hanging_sign",
            Self::Bricks => "bricks",
            Self::Cobbled => "cobbled",
            Self::Tiles => "tiles",
            Self::Pillar => "pillar",
        }
    }

    pub fn prefixed_recipe_group(self, prefix: &str) -> String {
        if self == Self::Cut {
            prefix.into()
        } else {
            format!("{prefix}_{}", self.recipe_group())
        }
    }

    pub const fn crafting_base(self) -> Option<Self> {
        match self {
            Self::Chiseled => Some(Self::Slab),
            Self::CustomHangingSign | Self::HangingSign => Some(Self::StrippedLog),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BlockFamily {
    pub base: Identifier,
    pub variants: BTreeMap<Variant, Identifier>,
    pub generate_model: bool,
    pub generate_crafting: bool,
    pub generate_smelting: bool,
    pub generate_stonecutting: bool,
    pub recipe_group_prefix: Option<String>,
    pub recipe_unlocked_by: Option<String>,
}

impl BlockFamily {
    pub fn new(base: Identifier) -> Self {
        Self {
            base,
            variants: BTreeMap::new(),
            generate_model: true,
            generate_crafting: true,
            generate_smelting: true,
            generate_stonecutting: false,
            recipe_group_prefix: None,
            recipe_unlocked_by: None,
        }
    }

    pub fn variant(mut self, variant: Variant, block: Identifier) -> Self {
        self.variants.insert(variant, block);
        self
    }

    pub fn get(&self, variant: Variant) -> Option<&Identifier> {
        self.variants.get(&variant)
    }
}

#[derive(Default)]
pub struct BlockFamilies(BTreeMap<Identifier, BlockFamily>);

impl BlockFamilies {
    pub fn insert(&mut self, family: BlockFamily) -> io::Result<()> {
        match self.0.entry(family.base.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(family);
                Ok(())
            }
            Entry::Occupied(slot) => Err(invalid(format!("duplicate block family {}", slot.key()))),
        }
    }

    pub fn get(&self, base: &Identifier) -> Option<&BlockFamily> {
        self.0.get(base)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &BlockFamily> {
        self.0.values()
    }

    pub fn vanilla() -> &'static Self {
        static VANILLA: LazyLock<BlockFamilies> = LazyLock::new(|| {
            #[derive(Deserialize)]
            struct Family {
                variants: BTreeMap<Variant, String>,
                model: Option<bool>,
                crafting: Option<bool>,
                smelting: Option<bool>,
                stonecutting: Option<bool>,
                group: Option<String>,
                unlocked_by: Option<String>,
            }
            let data: BTreeMap<String, Family> =
                serde_json::from_str(include_str!("data/block_families.json"))
                    .expect("valid Canvas block families");
            let families = data.into_iter().map(|(base, family)| {
                let base = Identifier::parse(&base).expect("valid block identifier");
                (
                    base.clone(),
                    BlockFamily {
                        base,
                        variants: family
                            .variants
                            .into_iter()
                            .map(|(variant, id)| {
                                (
                                    variant,
                                    Identifier::parse(&id).expect("valid block identifier"),
                                )
                            })
                            .collect(),
                        generate_model: family.model.unwrap_or(true),
                        generate_crafting: family.crafting.unwrap_or(true),
                        generate_smelting: family.smelting.unwrap_or(true),
                        generate_stonecutting: family.stonecutting.unwrap_or(false),
                        recipe_group_prefix: family.group,
                        recipe_unlocked_by: family.unlocked_by,
                    },
                )
            });
            BlockFamilies(families.collect())
        });
        &VANILLA
    }
}
