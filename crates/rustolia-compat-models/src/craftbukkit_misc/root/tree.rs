use super::Key;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftTreeType {
    Tree,
    BigTree,
    Redwood,
    TallRedwood,
    Jungle,
    SmallJungle,
    CocoaTree,
    JungleBush,
    RedMushroom,
    BrownMushroom,
    Swamp,
    Acacia,
    DarkOak,
    MegaRedwood,
    MegaPine,
    Birch,
    TallBirch,
    ChorusPlant,
    CrimsonFungus,
    WarpedFungus,
    Azalea,
    Mangrove,
    TallMangrove,
    Cherry,
    PaleOak,
    PaleOakCreaking,
    RedPoplar,
    OrangePoplar,
    YellowPoplar,
}

impl CraftTreeType {
    pub fn from_feature(key: &Key) -> Option<Self> {
        Some(match key.parts() {
            ("minecraft", "oak") => Self::Tree,
            ("minecraft", "oak_bees_005") => Self::Tree,
            ("minecraft", "fancy_oak") => Self::BigTree,
            ("minecraft", "fancy_oak_bees_005") => Self::BigTree,
            ("minecraft", "spruce") => Self::Redwood,
            ("minecraft", "pine") => Self::TallRedwood,
            ("minecraft", "mega_spruce") => Self::MegaRedwood,
            ("minecraft", "mega_pine") => Self::MegaPine,
            ("minecraft", "birch") => Self::Birch,
            ("minecraft", "birch_bees_005") => Self::Birch,
            ("minecraft", "super_birch_bees_0002") => Self::TallBirch,
            ("minecraft", "mega_jungle_tree") => Self::Jungle,
            ("minecraft", "jungle_tree_no_vine") => Self::SmallJungle,
            ("minecraft", "jungle_tree") => Self::CocoaTree,
            ("minecraft", "jungle_bush") => Self::JungleBush,
            ("minecraft", "huge_red_mushroom") => Self::RedMushroom,
            ("minecraft", "huge_brown_mushroom") => Self::BrownMushroom,
            ("minecraft", "swamp_oak") => Self::Swamp,
            ("minecraft", "acacia") => Self::Acacia,
            ("minecraft", "dark_oak") => Self::DarkOak,
            ("minecraft", "crimson_fungus") => Self::CrimsonFungus,
            ("minecraft", "crimson_fungus_planted") => Self::CrimsonFungus,
            ("minecraft", "warped_fungus") => Self::WarpedFungus,
            ("minecraft", "warped_fungus_planted") => Self::WarpedFungus,
            ("minecraft", "azalea_tree") => Self::Azalea,
            ("minecraft", "mangrove") => Self::Mangrove,
            ("minecraft", "tall_mangrove") => Self::TallMangrove,
            ("minecraft", "cherry") => Self::Cherry,
            ("minecraft", "cherry_bees_005") => Self::Cherry,
            ("minecraft", "pale_oak") => Self::PaleOak,
            ("minecraft", "pale_oak_bonemeal") => Self::PaleOak,
            ("minecraft", "pale_oak_creaking") => Self::PaleOakCreaking,
            ("minecraft", "red_poplar") => Self::RedPoplar,
            ("minecraft", "orange_poplar") => Self::OrangePoplar,
            ("minecraft", "yellow_poplar") => Self::YellowPoplar,
            _ => return None,
        })
    }
    pub fn feature(self, normal_world: bool) -> Option<Key> {
        let feature = match self {
            Self::Tree => "oak",
            Self::BigTree => "fancy_oak",
            Self::Redwood => "spruce",
            Self::TallRedwood => "pine",
            Self::Jungle => "mega_jungle_tree",
            Self::SmallJungle => "jungle_tree_no_vine",
            Self::CocoaTree => "jungle_tree",
            Self::JungleBush => "jungle_bush",
            Self::RedMushroom => "huge_red_mushroom",
            Self::BrownMushroom => "huge_brown_mushroom",
            Self::Swamp => "swamp_oak",
            Self::Acacia => "acacia",
            Self::DarkOak => "dark_oak",
            Self::MegaRedwood => "mega_spruce",
            Self::MegaPine => "mega_pine",
            Self::Birch => "birch",
            Self::TallBirch => "super_birch_bees_0002",
            Self::ChorusPlant => return None,
            Self::CrimsonFungus => {
                if normal_world {
                    "crimson_fungus_planted"
                } else {
                    "crimson_fungus"
                }
            }
            Self::WarpedFungus => {
                if normal_world {
                    "warped_fungus_planted"
                } else {
                    "warped_fungus"
                }
            }
            Self::Azalea => "azalea_tree",
            Self::Mangrove => "mangrove",
            Self::TallMangrove => "tall_mangrove",
            Self::Cherry => "cherry",
            Self::PaleOak => "pale_oak",
            Self::PaleOakCreaking => "pale_oak_creaking",
            Self::RedPoplar => "red_poplar",
            Self::OrangePoplar => "orange_poplar",
            Self::YellowPoplar => "yellow_poplar",
        };
        Key::new("minecraft", feature).ok()
    }
}
